//! サーバー起動、ルーティング、ログインと共通の権限確認。
//! 既定ではローカルホストで待ち受け、明示的に許可した場合のみ指定 IP で試用できる。

use axum::{extract::{MatchedPath, Path, Query, Request, State, ConnectInfo}, http::{header, HeaderMap, HeaderValue, StatusCode}, middleware::{self, Next}, response::{Html, IntoResponse, Response}, routing::{get, post}, Json, Router};
use rand::{rngs::OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sqlx::{mysql::MySqlPoolOptions, MySql, MySqlPool, QueryBuilder};
use std::{collections::HashMap, env, net::SocketAddr, sync::{Arc, Mutex, atomic::{AtomicU64, Ordering}}, time::{Duration, Instant}};
use tracing::Instrument;
use tracing_subscriber::{filter::filter_fn, layer::SubscriberExt, util::SubscriberInitExt, EnvFilter, Layer};
mod production;
mod equipment;
mod master;
mod cost;
mod access_log;
mod unit_price;
mod production_excel;
mod product_cost;
mod op_process_time;
mod wp_process_time;
mod pd_process_time;
mod production_gantt;
mod power_usage;
mod process_time_stats;
mod equipment_utilization;

#[derive(Clone)]
/// 各ハンドラーで共有する DB 接続プールと、メモリ内セッション。
struct AppState { pool: MySqlPool, sessions: Arc<Mutex<HashMap<String, Session>>> }
struct Session { user_id: String, expires: Instant }
#[derive(Serialize, sqlx::FromRow)]
struct User { user_id: String, user_name: String, role_name: String, save_authority_flag: Option<i64> }
#[derive(Serialize, sqlx::FromRow)]
struct Menu { menu_id: String, menu_name: String, path: Option<String>, parent_menu_id: Option<String> }
#[derive(Deserialize)]
struct Login { user_id: String }
#[derive(Serialize)]
struct Identity { user: User, menus: Vec<Menu> }
#[derive(Clone)]
struct LogUser(String);
#[derive(Clone, Copy)]
struct LogScreen(&'static str);
#[derive(Deserialize)]
struct PageView { page: String }
static REQUEST_SEQUENCE: AtomicU64 = AtomicU64::new(1);
type ApiError = (StatusCode, &'static str);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DbEnvironment { Development, Uat, Production, Unknown }
/// 設定された DB ユーザーが重複する場合は環境を確定しない。
fn db_environment(login:&str,uat_user:Option<&str>,production_user:Option<&str>)->DbEnvironment {
    if login.is_empty(){return DbEnvironment::Unknown;}
    let matches=|user:Option<&str>| user.map(str::trim).is_some_and(|user|!user.is_empty()&&user==login);
    let dev=login=="pcdt_dev";let uat=matches(uat_user);let production=matches(production_user);
    match (dev,uat,production) {
        (true,false,false)=>DbEnvironment::Development,
        (false,true,false)=>DbEnvironment::Uat,
        (false,false,true)=>DbEnvironment::Production,
        _=>DbEnvironment::Unknown,
    }
}
fn environment_script(environment:DbEnvironment)->Response {
    let body=match environment {
        DbEnvironment::Development=>"document.documentElement.dataset.environment='development';",
        DbEnvironment::Uat=>"document.documentElement.dataset.environment='uat';",
        DbEnvironment::Production=>"document.documentElement.dataset.environment='production';",
        DbEnvironment::Unknown=>"document.documentElement.dataset.environment='unknown';",
    };
    ([(header::CONTENT_TYPE,"text/javascript; charset=utf-8"),(header::CACHE_CONTROL,"no-store")],body).into_response()
}

/// ID のみのログインを使用するため、LAN での待受は明示設定と個別 IP を必要とする。
fn validate_bind_address(address: SocketAddr, allow_insecure_lan: bool) -> Result<(), &'static str> {
    if address.ip().is_loopback() { return Ok(()); }
    if !allow_insecure_lan { return Err("LAN での試用には ALLOW_INSECURE_LAN=1 の設定が必要です"); }
    if address.ip().is_unspecified() || address.ip().is_multicast() { return Err("BIND_ADDRESS には公開するネットワークの具体的な IP アドレスを指定してください"); }
    Ok(())
}

#[tokio::main]
/// 設定を読み込み、DB 接続を確立して HTTP サーバーを起動する。
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotenvy::dotenv().ok();
    let log_dir = env::var("ACCESS_LOG_DIR").unwrap_or_else(|_| "logs".into());
    let log_file_name = env::var("ACCESS_LOG_FILE_NAME").unwrap_or_else(|_| "access.log".into());
    let max_size_mb = access_log::config_value("ACCESS_LOG_MAX_SIZE_MB", 10, false)?;
    let max_files = access_log::config_value("ACCESS_LOG_MAX_FILES", 0, true)?;
    let max_size = max_size_mb.checked_mul(1024 * 1024).ok_or("ACCESS_LOG_MAX_SIZE_MB が大きすぎます")?;
    let access_file = access_log::AccessLogWriter::new(&log_dir, &log_file_name, max_size, max_files)?;
    let (access_writer, _access_guard) = tracing_appender::non_blocking::NonBlockingBuilder::default()
        .lossy(false)
        .finish(access_file);
    let console = tracing_subscriber::fmt::layer()
        .with_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("rust_pcdt=info")));
    let access_log = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_writer(access_writer)
        .with_filter(filter_fn(|metadata| metadata.is_span() || metadata.target() == "rust_pcdt::access" || metadata.target() == "rust_pcdt::lifecycle" || metadata.target() == "sqlx::query" || (metadata.target() == "rust_pcdt" && *metadata.level() == tracing::Level::ERROR)));
    tracing_subscriber::registry().with(console).with(access_log).init();
    let database_url = env::var("DATABASE_URL").map_err(|_| "DATABASE_URL を設定してください")?;
    let address: SocketAddr = env::var("BIND_ADDRESS").unwrap_or_else(|_| "127.0.0.1:3000".into()).parse()?;
    let allow_insecure_lan = env::var("ALLOW_INSECURE_LAN").as_deref() == Ok("1");
    validate_bind_address(address, allow_insecure_lan)?;
    if !address.ip().is_loopback() { tracing::warn!(%address, "ID のみのログインでネットワークからアクセス可能です。テスト用途に限ってください"); }
    let pool = MySqlPoolOptions::new().max_connections(5).acquire_timeout(Duration::from_secs(5)).connect(&database_url).await?;
    let db_login:String=sqlx::query_scalar("SELECT SUBSTRING_INDEX(USER(),'@',1)").fetch_one(&pool).await?;
    let uat_user=env::var("PCDT_UAT_DB_USER").ok();
    let production_user=env::var("PCDT_PRODUCTION_DB_USER").ok();
    let environment=db_environment(&db_login,uat_user.as_deref(),production_user.as_deref());
    let state = AppState { pool, sessions: Arc::new(Mutex::new(HashMap::new())) };
    let app = Router::new().route("/", get(index)).route("/login", get(index)).route("/app.css", get(css)).route("/app.js", get(js)).route("/production.js", get(production_js)).route("/equipment.js", get(equipment_js)).route("/cost.js", get(cost_js)).route("/unit-price.js", get(unit_price_js)).route("/product-cost.js", get(product_cost_js))
        .route("/environment.js", get(move || async move { environment_script(environment) }))
        .route("/api/login", post(login)).route("/api/logout", post(logout)).route("/api/session", get(session)).route("/api/wp", get(equipment::list_wp))
        .route("/api/page-view", post(page_view))
        .route("/api/roles", get(master::list_roles).post(master::create_role)).route("/api/roles/{name}", axum::routing::put(master::update_role).delete(master::delete_role))
        .route("/api/users", get(master::list_users).post(master::create_user)).route("/api/user-roles", get(master::user_roles)).route("/api/users/{id}", axum::routing::put(master::update_user).delete(master::delete_user))
        .route("/api/menus", get(master::list_menus).post(master::create_menu)).route("/api/menus/{id}", axum::routing::put(master::update_menu).delete(master::delete_menu))
        .route("/api/role-menu/options", get(master::role_menu_options)).route("/api/role-menu/{name}", get(master::get_role_menus).put(master::save_role_menus))
        .route("/api/production/choices", get(production::choices))
        .route("/api/process-time-stats", get(process_time_stats::calculate))
        .route("/process-time-stats.js", get(process_time_stats_js))
        .route("/api/op-process-time", get(op_process_time::calculate))
        .route("/api/production-gantt/choices", get(production_gantt::choices))
        .route("/api/production-gantt", get(production_gantt::records))
        .route("/api/power-usage/choices", get(power_usage::choices))
        .route("/api/power-usage", get(power_usage::list).put(power_usage::update))
        .route("/power-usage.js", get(power_usage_js))
        .route("/api/production-gantt/equipment-choices", get(production_gantt::equipment_choices))
        .route("/api/production-gantt/equipment", get(production_gantt::equipment_records))
        .route("/api/equipment-utilization", get(equipment_utilization::calculate))
        .route("/api/equipment-utilization/choices", get(equipment_utilization::choices))
        .route("/equipment-utilization.js", get(equipment_utilization_js))
        .route("/production-gantt.js", get(production_gantt_js))
        .route("/equipment-gantt.js", get(equipment_gantt_js))
        .route("/api/pd-process-time", get(pd_process_time::calculate))
        .route("/api/pd-process-time/excel", post(pd_process_time::excel).layer(axum::extract::DefaultBodyLimit::max(10 * 1024 * 1024)))
        .route("/pd-process-time.js", get(pd_process_time_js))
        .route("/api/wp-process-time/choices", get(wp_process_time::choices))
        .route("/api/wp-process-time", get(wp_process_time::calculate))
        .route("/api/wp-process-time/excel", post(wp_process_time::excel).layer(axum::extract::DefaultBodyLimit::max(10 * 1024 * 1024)))
        .route("/wp-process-time.js", get(wp_process_time_js))
        .route("/api/op-process-time/excel", post(op_process_time::excel))
        .route("/op-process-time.js", get(op_process_time_js))
        .route("/api/production/lead-list", get(production::lead_list))
        .route("/api/production/lead-setting", get(production::lead_setting).put(production::save_lead_setting))
        .route("/api/production/forecast", get(production::forecast).put(production::save_forecast))
        .route("/api/production/lead-setting/excel", post(production_excel::export_lead))
        .route("/api/production/forecast/excel", post(production_excel::export_forecast))
        .route("/api/production/lead-setting/excel/preview", post(production_excel::preview_lead).layer(axum::extract::DefaultBodyLimit::max(10 * 1024 * 1024 + 65536)))
        .route("/api/production/forecast/excel/preview", post(production_excel::preview_forecast).layer(axum::extract::DefaultBodyLimit::max(10 * 1024 * 1024 + 65536)))
        .route("/api/equipment/choices", get(equipment::wp_choices))
        .route("/api/equipment/categories", axum::routing::put(equipment::save_categories))
        .route("/api/equipment/{id}", get(equipment::wp_detail).put(equipment::save_wp))
        .route("/api/recipes/choices", get(equipment::recipe_choices))
        .route("/api/recipes/detail", get(equipment::recipe_detail).put(equipment::save_recipe))
        .route("/api/cost/choices", get(cost::choices))
        .route("/api/cost/material", get(cost::material))
        .route("/api/cost/material-result/excel", post(cost::material_excel).layer(axum::extract::DefaultBodyLimit::max(10 * 1024 * 1024)))
        .route("/api/cost/maintenance", get(cost::maintenance))
        .route("/api/product-cost/choices", get(product_cost::choices))
        .route("/api/product-cost/calculate", get(product_cost::calculate))
        .route("/api/product-cost/excel", post(product_cost::excel).layer(axum::extract::DefaultBodyLimit::max(10 * 1024 * 1024)))
        .route("/api/unit-prices", get(unit_price::list))
        .route("/api/unit-prices/excel", get(unit_price::export))
        .route("/api/unit-prices/preview", post(unit_price::preview).layer(axum::extract::DefaultBodyLimit::max(10 * 1024 * 1024 + 65536)))
        .route("/api/unit-prices/import", post(unit_price::import).layer(axum::extract::DefaultBodyLimit::max(10 * 1024 * 1024 + 65536)))
        .with_state(state.clone())
        .layer(middleware::from_fn_with_state(state, log_access));
    let listener = tokio::net::TcpListener::bind(address).await?;
    tracing::info!(target: "rust_pcdt::lifecycle", %address, "サーバーを起動しました");
    let result = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).with_graceful_shutdown(async { let _ = tokio::signal::ctrl_c().await; }).await;
    match &result {
        Ok(()) => tracing::info!(target: "rust_pcdt::lifecycle", "サーバーを停止しました"),
        Err(error) => tracing::error!(target: "rust_pcdt::lifecycle", %error, "サーバーがエラーにより停止しました"),
    }
    result?;
    Ok(())
}

/// 有効なセッションのユーザーとリクエスト ID を SQL・アクセスログに関連付ける。
async fn log_access(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let start = Instant::now();
    let method = request.method().clone();
    let route = request.extensions().get::<MatchedPath>().map(|path| path.as_str().to_owned()).unwrap_or_else(|| "<unmatched>".into());
    let peer = request.extensions().get::<ConnectInfo<SocketAddr>>().map(|info| info.0.ip().to_string()).unwrap_or_else(|| "unknown".into());
    let user = session_user(&state, request.headers()).ok();
    let request_id = REQUEST_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let span = tracing::info_span!("request", request_id, user_id = tracing::field::Empty);
    if let Some(user) = &user { span.record("user_id", tracing::field::debug(user)); }
    let response = next.run(request).instrument(span.clone()).await;
    let user = response.extensions().get::<LogUser>().map(|value| value.0.as_str()).or(user.as_deref()).unwrap_or("未ログイン");
    let screen = response.extensions().get::<LogScreen>().map(|value| value.0).unwrap_or(if route == "/api/login" { "ログイン" } else { "—" });
    let _entered = span.enter();
    tracing::info!(target: "rust_pcdt::access", client_ip = %peer, user_id = ?user, screen = ?screen, %method, route = %route, status = response.status().as_u16(), elapsed_ms = start.elapsed().as_millis(), "HTTP access");
    response
}

/// SPA の画面切替を記録する。画面名はサーバー側の許可リストからのみ選ぶ。
async fn page_view(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<PageView>) -> Result<Response, ApiError> {
    let (permission, name) = match input.page.as_str() {
        "home" => (None, "ホーム"),
        "wpmaster" => (Some("WpMaster"), "装置マスタ"),
        "recipesetting" => (Some("RecipeSetting"), "レシピ設定"),
        "leadtimelist" => (Some("LeadTimeList"), "リードタイム一覧"),
        "processtimestats" => (Some("ProcessTimeStats"), "実績時間集計"),
        "opprocesstime" => (Some("OpProcessTime"), "大工程処理時間集計"),
        "pdrawprocesstime" => (Some("PdRawProcessTime"), "機種別処理時間集計"),
        "wpprocesstime" => (Some("WpProcessTime"), "装置処理時間集計"),
        "production-gantt" => (Some("production-gantt"), "生産ガントチャート"),
        "powerusage" => (Some("PowerUsage"), "用力設定"),
        "equipment-gantt" => (Some("production-gantt"), "装置ガントチャート"),
        "equipment-utilization" => (Some("production-gantt"), "装置稼働状況"),
        "leadtimesetting" => (Some("LeadTimeSetting"), "リードタイム設定"),
        "wfforecastmaster" => (Some("WfForecastMaster"), "Wafer投入数設定"),
        "materialcostbudget" => (Some("MaterialCostBudget"), "材料コスト集計（予定）"),
        "materialcostresult" => (Some("MaterialCostResult"), "材料コスト集計（実績）"),
        "wpmaintebudget" => (Some("WpMainteBudget"), "装置メンテナンスコスト集計"),
        "usermaster" => (Some("UserMaster"), "ユーザーマスタ"),
        "rolemaster" => (Some("RoleMaster"), "ロールマスタ"),
        "menumaster" => (Some("MenuMaster"), "メニューマスタ"),
        "rolemenumaster" => (Some("RoleMenuMaster"), "ロールメニュー設定"),
        "paymentucplusmaster" => (Some("PaymentUcPlusMaster"), "単価マスタ"),
        "costpd" => (Some("CostPd"), "機種コスト集計"),
        _ => return Err((StatusCode::BAD_REQUEST, "画面が存在しません")),
    };
    if let Some(permission) = permission { authorize(&state, &headers, permission, false).await?; } else { session_user(&state, &headers)?; }
    let mut response = StatusCode::NO_CONTENT.into_response();
    response.extensions_mut().insert(LogScreen(name));
    Ok(response)
}

async fn index() -> Html<&'static str> { Html(include_str!("../static/index.html")) }
async fn css() -> impl IntoResponse { ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], include_str!("../static/app.css")) }
async fn op_process_time_js() -> impl IntoResponse { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../static/op-process-time.js")) }
async fn wp_process_time_js() -> impl IntoResponse { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../static/wp-process-time.js")) }
async fn pd_process_time_js() -> impl IntoResponse { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../static/pd-process-time.js")) }
async fn production_gantt_js() -> impl IntoResponse { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../static/production-gantt.js")) }
async fn equipment_gantt_js() -> impl IntoResponse { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../static/equipment-gantt.js")) }
async fn equipment_utilization_js() -> impl IntoResponse { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../static/equipment-utilization.js")) }
async fn power_usage_js() -> impl IntoResponse { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../static/power-usage.js")) }
async fn process_time_stats_js() -> impl IntoResponse { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../static/process-time-stats.js")) }
async fn js() -> impl IntoResponse { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../static/app.js")) }
async fn production_js() -> impl IntoResponse { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../static/production.js")) }
async fn equipment_js() -> impl IntoResponse { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../static/equipment.js")) }
async fn cost_js() -> impl IntoResponse { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../static/cost.js")) }
async fn unit_price_js() -> impl IntoResponse { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../static/unit-price.js")) }
async fn product_cost_js() -> impl IntoResponse { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../static/product-cost.js")) }
fn db_error(err: sqlx::Error) -> ApiError { tracing::error!(error = %err, "データベース操作に失敗しました"); (StatusCode::INTERNAL_SERVER_ERROR, "データベースの処理に失敗しました") }
fn token(headers: &HeaderMap) -> Option<&str> {
    headers.get(header::COOKIE)?.to_str().ok()?.split(';').filter_map(|part| part.trim().split_once('=')).find(|(name, _)| *name == "pcdt_session").map(|(_, value)| value)
}
/// Cookie のセッションを検証し、有効期限切れのセッションを取り除く。
fn session_user(state: &AppState, headers: &HeaderMap) -> Result<String, ApiError> {
    let mut sessions = state.sessions.lock().map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "セッションエラー"))?;
    sessions.retain(|_, session| session.expires > Instant::now());
    token(headers).and_then(|key| sessions.get(key)).map(|session| session.user_id.clone()).ok_or((StatusCode::UNAUTHORIZED, "ログインしてください"))
}
/// 現在のユーザーとロール別メニューを DB から取得する。
async fn identity(state: &AppState, user_id: &str) -> Result<Identity, ApiError> {
    let user = sqlx::query_as::<_, User>("SELECT U.user_id, U.user_name, U.role_name, CAST(R.save_authority_flag AS SIGNED) AS save_authority_flag FROM user U INNER JOIN role R ON U.role_name = R.roleName WHERE U.user_id = ?")
        .bind(user_id).fetch_optional(&state.pool).await.map_err(db_error)?.ok_or((StatusCode::UNAUTHORIZED, "ユーザーが存在しないか、ロールが未設定です"))?;
    let menus = sqlx::query_as::<_, Menu>("SELECT M.menu_id, M.menu_name, M.path, M.parent_menu_id FROM role_menu RM INNER JOIN menu M ON RM.menu_id = M.menu_id WHERE RM.roleName = ? ORDER BY M.sort_order, M.menu_id")
        .bind(&user.role_name).fetch_all(&state.pool).await.map_err(db_error)?;
    Ok(Identity { user, menus })
}
/// メニューへのアクセス権と、更新時の保存権限を確認する。
async fn authorize(state: &AppState, headers: &HeaderMap, path: &str, write: bool) -> Result<Identity, ApiError> {
    let user_id = session_user(state, headers)?;
    let identity = identity(state, &user_id).await?;
    if !identity.menus.iter().any(|m| m.path.as_deref().map(|p| p.trim_matches('/').eq_ignore_ascii_case(path)).unwrap_or(false)) || (write && identity.user.save_authority_flag != Some(1)) {
        return Err((StatusCode::FORBIDDEN, "この操作の権限がありません"));
    }
    Ok(identity)
}
/// 既存のユーザー ID を確認し、８時間有効なセッションを発行する。
/// パスワードの検証は行わないため、本人認証としては使用できない。
async fn login(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<Login>) -> Result<impl IntoResponse, ApiError> {
    let id = input.user_id.trim();
    if id.is_empty() || id.len() > 128 { return Err((StatusCode::BAD_REQUEST, "ユーザー ID を入力してください")); }
    let identity = identity(&state, id).await?;
    tracing::Span::current().record("user_id", tracing::field::debug(&identity.user.user_id));
    let log_user = LogUser(identity.user.user_id.clone());
    let mut bytes = [0u8; 32]; OsRng.fill_bytes(&mut bytes);
    let key: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let mut sessions = state.sessions.lock().map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "セッションエラー"))?;
    sessions.retain(|_, s| s.expires > Instant::now());
    if let Some(old) = token(&headers) { sessions.remove(old); }
    sessions.insert(key.clone(), Session { user_id: identity.user.user_id.clone(), expires: Instant::now() + Duration::from_secs(8 * 3600) });
    let cookie = HeaderValue::from_str(&format!("pcdt_session={key}; HttpOnly; SameSite=Strict; Path=/; Max-Age=28800")).map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "セッションエラー"))?;
    let mut response = ([(header::SET_COOKIE, cookie)], Json(identity)).into_response();
    response.extensions_mut().insert(log_user);
    Ok(response)
}
/// サーバー内のセッションを削除し、ブラウザーの Cookie を失効させる。
async fn logout(State(state): State<AppState>, headers: HeaderMap, Json(_): Json<serde_json::Value>) -> Result<impl IntoResponse, ApiError> {
    if let Some(key) = token(&headers) { state.sessions.lock().map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "セッションエラー"))?.remove(key); }
    Ok(([(header::SET_COOKIE, "pcdt_session=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0")], StatusCode::NO_CONTENT))
}
async fn session(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<Identity>, ApiError> {
    let user_id = session_user(&state, &headers)?;
    Ok(Json(identity(&state, &user_id).await?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::equipment::{list_wp, WpFilter};
    use crate::master::{get_role_menus, list_menus, list_roles, list_users, replace_role_menus, role_menu_options, user_roles};
    #[test]
    fn db_environment_requires_unique_known_login() {
        assert_eq!(db_environment("pcdt_dev",None,None),DbEnvironment::Development);
        assert_eq!(db_environment("uat_login",Some("uat_login"),Some("prod_login")),DbEnvironment::Uat);
        assert_eq!(db_environment("prod_login",Some("uat_login"),Some("prod_login")),DbEnvironment::Production);
        assert_eq!(db_environment("unknown",None,None),DbEnvironment::Unknown);
        assert_eq!(db_environment("pcdt_dev",Some("pcdt_dev"),None),DbEnvironment::Unknown);
        assert_eq!(db_environment("shared",Some("shared"),Some("shared")),DbEnvironment::Unknown);
        assert_eq!(db_environment("",Some(""),None),DbEnvironment::Unknown);
    }
    #[tokio::test]
    async fn environment_script_is_uncached_and_contains_no_db_identity(){
        let response=environment_script(DbEnvironment::Development);
        assert_eq!(response.headers()[header::CACHE_CONTROL],"no-store");
        let body=axum::body::to_bytes(response.into_body(),1024).await.unwrap();
        let text=std::str::from_utf8(&body).unwrap();
        assert!(text.contains("'development'"));assert!(!text.contains("pcdt_dev"));
    }
    #[tokio::test]
    #[ignore="開発用 MySQL が必要です"]
    async fn identifies_current_development_connection(){
        dotenvy::dotenv().ok();
        let pool=MySqlPoolOptions::new().connect(&env::var("DATABASE_URL").unwrap()).await.unwrap();
        let login:String=sqlx::query_scalar("SELECT SUBSTRING_INDEX(USER(),'@',1)").fetch_one(&pool).await.unwrap();
        assert_eq!(db_environment(&login,None,None),DbEnvironment::Development);
    }
    #[test]
    fn access_log_records_result_without_url_values() {
        use std::io::{self, Write};
        use tower::ServiceExt;

        #[derive(Clone)]
        struct Capture(Arc<Mutex<Vec<u8>>>);
        impl Write for Capture {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> io::Result<()> { Ok(()) }
        }

        let captured = Arc::new(Mutex::new(Vec::new()));
        let output = captured.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .without_time()
            .with_writer(move || Capture(output.clone()))
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            runtime.block_on(async {
                let pool = MySqlPoolOptions::new().connect_lazy("mysql://user:pass@127.0.0.1/test").unwrap();
                let mut sessions = HashMap::new();
                sessions.insert("session-token".into(), Session { user_id: "test-user".into(), expires: Instant::now() + Duration::from_secs(60) });
                let state = AppState { pool, sessions: Arc::new(Mutex::new(sessions)) };
                let app = Router::new()
                    .route("/items/{id}", get(|| async { StatusCode::NO_CONTENT }))
                    .route("/api/page-view", post(page_view))
                    .with_state(state.clone())
                    .layer(middleware::from_fn_with_state(state, log_access));
                let mut request = Request::builder().uri("/items/private-id?token=private-value").header(header::COOKIE, "pcdt_session=session-token").body(axum::body::Body::empty()).unwrap();
                request.extensions_mut().insert(ConnectInfo("192.0.2.8:4321".parse::<SocketAddr>().unwrap()));
                let response = app.clone().oneshot(request).await.unwrap();
                assert_eq!(response.status(), StatusCode::NO_CONTENT);
                let response = app.clone().oneshot(Request::builder().uri("/private-unknown").body(axum::body::Body::empty()).unwrap()).await.unwrap();
                assert_eq!(response.status(), StatusCode::NOT_FOUND);
                let response = app.clone().oneshot(Request::builder().method("POST").uri("/api/page-view").header(header::CONTENT_TYPE, "application/json").header(header::COOKIE, "pcdt_session=session-token").body(axum::body::Body::from(r#"{"page":"home"}"#)).unwrap()).await.unwrap();
                assert_eq!(response.status(), StatusCode::NO_CONTENT);
                let response = app.oneshot(Request::builder().method("POST").uri("/api/page-view").header(header::CONTENT_TYPE, "application/json").body(axum::body::Body::from(r#"{"page":"home"}"#)).unwrap()).await.unwrap();
                assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
            });
        });
        let log = String::from_utf8(captured.lock().unwrap().clone()).unwrap();
        assert!(log.contains("client_ip=192.0.2.8"));
        assert!(log.contains("route=/items/{id}"));
        assert!(log.contains("status=204"));
        assert!(log.contains("test-user"));
        assert!(log.contains("ホーム"));
        assert!(!log.contains("session-token"));
        assert!(log.contains("route=<unmatched>"));
        assert!(log.contains("status=404"));
        assert!(!log.contains("private-id"));
        assert!(!log.contains("private-value"));
        assert!(!log.contains("private-unknown"));
    }
    #[test]
    fn bind_address_requires_explicit_lan_opt_in() {
        assert!(validate_bind_address("127.0.0.1:3000".parse().unwrap(), false).is_ok());
        assert!(validate_bind_address("192.168.1.20:3000".parse().unwrap(), false).is_err());
        assert!(validate_bind_address("192.168.1.20:3000".parse().unwrap(), true).is_ok());
        assert!(validate_bind_address("0.0.0.0:3000".parse().unwrap(), true).is_err());
        assert!(validate_bind_address("[::]:3000".parse().unwrap(), true).is_err());
    }
    #[tokio::test]
    #[ignore = "開発用 MySQL が必要です"]
    async fn login_permissions_and_logout_against_development_db() {
        dotenvy::dotenv().ok();
        let pool = MySqlPoolOptions::new().connect(&env::var("DATABASE_URL").unwrap()).await.unwrap();
        let user_id: String = sqlx::query_scalar("SELECT U.user_id FROM user U JOIN role R ON U.role_name = R.roleName JOIN role_menu RM ON RM.roleName = R.roleName JOIN menu M ON M.menu_id = RM.menu_id WHERE LOWER(TRIM(BOTH '/' FROM M.path)) = 'wpmaster' LIMIT 1").fetch_one(&pool).await.expect("装置マスタ権限を持つテストユーザーが必要です");
        let state = AppState { pool, sessions: Arc::new(Mutex::new(HashMap::new())) };
        assert_eq!(session_user(&state, &HeaderMap::new()).unwrap_err().0, StatusCode::UNAUTHORIZED);
        let response = login(State(state.clone()), HeaderMap::new(), Json(Login { user_id })).await.unwrap().into_response();
        let cookie = response.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap();
        let mut headers = HeaderMap::new(); headers.insert(header::COOKIE, HeaderValue::from_str(cookie).unwrap());
        let identity = session(State(state.clone()), headers.clone()).await.unwrap().0;
        assert!(identity.menus.iter().any(|m| m.path.as_deref().map(|p| p.trim_matches('/').eq_ignore_ascii_case("WpMaster")).unwrap_or(false)));
        let _ = list_wp(State(state.clone()), headers.clone(), Query(WpFilter::default())).await.unwrap();
        logout(State(state.clone()), headers.clone(), Json(serde_json::json!({}))).await.unwrap();
        assert_eq!(session_user(&state, &headers).unwrap_err().0, StatusCode::UNAUTHORIZED);
    }
    #[tokio::test]
    #[ignore = "開発用 MySQL が必要です"]
    async fn master_lists_require_menu_permissions() {
        dotenvy::dotenv().ok();
        let pool = MySqlPoolOptions::new().connect(&env::var("DATABASE_URL").unwrap()).await.unwrap();
        let state = AppState { pool, sessions: Arc::new(Mutex::new(HashMap::new())) };
        for path in ["RoleMaster", "UserMaster"] {
            let user_id: String = sqlx::query_scalar("SELECT U.user_id FROM user U JOIN role R ON U.role_name = R.roleName JOIN role_menu RM ON RM.roleName = R.roleName JOIN menu M ON M.menu_id = RM.menu_id WHERE LOWER(TRIM(BOTH '/' FROM M.path)) = LOWER(?) LIMIT 1").bind(path).fetch_one(&state.pool).await.expect("対象マスタの権限を持つテストユーザーが必要です");
            let response = login(State(state.clone()), HeaderMap::new(), Json(Login { user_id })).await.unwrap().into_response();
            let cookie = response.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap();
            let mut headers = HeaderMap::new(); headers.insert(header::COOKIE, HeaderValue::from_str(cookie).unwrap());
            if path == "RoleMaster" { let _ = list_roles(State(state.clone()), headers).await.unwrap(); }
            else { let _ = list_users(State(state.clone()), headers.clone()).await.unwrap(); let _ = user_roles(State(state.clone()), headers).await.unwrap(); }
        }
    }
    #[tokio::test]
    #[ignore = "開発用 MySQL が必要です"]
    async fn menu_management_and_assignment_rollback() {
        dotenvy::dotenv().ok();
        let pool = MySqlPoolOptions::new().connect(&env::var("DATABASE_URL").unwrap()).await.unwrap();
        let state = AppState { pool, sessions: Arc::new(Mutex::new(HashMap::new())) };
        for path in ["MenuMaster", "RoleMenuMaster"] {
            let user_id: String = sqlx::query_scalar("SELECT U.user_id FROM user U JOIN role R ON U.role_name = R.roleName JOIN role_menu RM ON RM.roleName = R.roleName JOIN menu M ON M.menu_id = RM.menu_id WHERE LOWER(TRIM(BOTH '/' FROM M.path)) = LOWER(?) LIMIT 1").bind(path).fetch_one(&state.pool).await.expect("対象マスタの権限を持つテストユーザーが必要です");
            let response = login(State(state.clone()), HeaderMap::new(), Json(Login { user_id })).await.unwrap().into_response();
            let cookie = response.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap();
            let mut headers = HeaderMap::new(); headers.insert(header::COOKIE, HeaderValue::from_str(cookie).unwrap());
            if path == "MenuMaster" { let _ = list_menus(State(state.clone()), headers).await.unwrap(); }
            else {
                let options = role_menu_options(State(state.clone()), headers.clone()).await.unwrap().0;
                let role = options.roles.first().expect("ロールが必要です");
                let original = get_role_menus(State(state.clone()), headers, Path(role.role_name.clone())).await.unwrap().0;
                let mut tx = state.pool.begin().await.unwrap();
                let valid: Vec<String> = original.iter().filter(|id| options.menus.iter().any(|m| &m.menu_id == *id)).cloned().collect();
                replace_role_menus(&mut tx, &role.role_name, &valid).await.unwrap();
                let after: Vec<String> = sqlx::query_scalar("SELECT menu_id FROM role_menu WHERE roleName = ? ORDER BY menu_id").bind(&role.role_name).fetch_all(&mut *tx).await.unwrap();
                assert_eq!(valid, after);
                assert_eq!(replace_role_menus(&mut tx, &role.role_name, &["__nonexistent_test_menu__".into()]).await.unwrap_err().0, StatusCode::BAD_REQUEST);
                tx.rollback().await.unwrap();
                let restored: Vec<String> = sqlx::query_scalar("SELECT menu_id FROM role_menu WHERE roleName = ? ORDER BY menu_id").bind(&role.role_name).fetch_all(&state.pool).await.unwrap();
                assert_eq!(original, restored);
            }
        }
    }
}
