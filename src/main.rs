//! サーバー起動、ルーティング、ログインと共通の権限確認。
//! 既存版と互換のユーザー ID のみのログインを使うため、待受先はローカルホストに限定する。

use axum::{extract::{Path, Query, State}, http::{header, HeaderMap, HeaderValue, StatusCode}, response::{Html, IntoResponse}, routing::{get, post}, Json, Router};
use rand::{rngs::OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sqlx::{mysql::MySqlPoolOptions, MySql, MySqlPool, QueryBuilder};
use std::{collections::HashMap, env, net::SocketAddr, sync::{Arc, Mutex}, time::{Duration, Instant}};
use tracing_subscriber::EnvFilter;
mod production;
mod equipment;
mod master;
mod cost;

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
type ApiError = (StatusCode, &'static str);

#[tokio::main]
/// 設定を読み込み、DB 接続を確立して HTTP サーバーを起動する。
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt().with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("rust_pcdt=info"))).init();
    let database_url = env::var("DATABASE_URL").map_err(|_| "DATABASE_URL を設定してください")?;
    let address: SocketAddr = env::var("BIND_ADDRESS").unwrap_or_else(|_| "127.0.0.1:3000".into()).parse()?;
    if !address.ip().is_loopback() { return Err("ID のみのログインを使用するため、BIND_ADDRESS にはローカルホストを指定してください".into()); }
    let pool = MySqlPoolOptions::new().max_connections(5).acquire_timeout(Duration::from_secs(5)).connect(&database_url).await?;
    let app = Router::new().route("/", get(index)).route("/login", get(index)).route("/app.css", get(css)).route("/app.js", get(js)).route("/production.js", get(production_js)).route("/equipment.js", get(equipment_js)).route("/cost.js", get(cost_js))
        .route("/api/login", post(login)).route("/api/logout", post(logout)).route("/api/session", get(session)).route("/api/wp", get(equipment::list_wp))
        .route("/api/roles", get(master::list_roles).post(master::create_role)).route("/api/roles/{name}", axum::routing::put(master::update_role).delete(master::delete_role))
        .route("/api/users", get(master::list_users).post(master::create_user)).route("/api/user-roles", get(master::user_roles)).route("/api/users/{id}", axum::routing::put(master::update_user).delete(master::delete_user))
        .route("/api/menus", get(master::list_menus).post(master::create_menu)).route("/api/menus/{id}", axum::routing::put(master::update_menu).delete(master::delete_menu))
        .route("/api/role-menu/options", get(master::role_menu_options)).route("/api/role-menu/{name}", get(master::get_role_menus).put(master::save_role_menus))
        .route("/api/production/choices", get(production::choices))
        .route("/api/production/lead-list", get(production::lead_list))
        .route("/api/production/lead-setting", get(production::lead_setting).put(production::save_lead_setting))
        .route("/api/production/forecast", get(production::forecast).put(production::save_forecast))
        .route("/api/equipment/choices", get(equipment::wp_choices))
        .route("/api/equipment/categories", axum::routing::put(equipment::save_categories))
        .route("/api/equipment/{id}", get(equipment::wp_detail).put(equipment::save_wp))
        .route("/api/recipes/choices", get(equipment::recipe_choices))
        .route("/api/recipes/detail", get(equipment::recipe_detail).put(equipment::save_recipe))
        .route("/api/cost/choices", get(cost::choices))
        .route("/api/cost/material", get(cost::material))
        .route("/api/cost/maintenance", get(cost::maintenance))
        .with_state(AppState { pool, sessions: Arc::new(Mutex::new(HashMap::new())) });
    let listener = tokio::net::TcpListener::bind(address).await?;
    tracing::info!(%address, "PCDT を起動しました");
    axum::serve(listener, app).with_graceful_shutdown(async { let _ = tokio::signal::ctrl_c().await; }).await?;
    Ok(())
}

async fn index() -> Html<&'static str> { Html(include_str!("../static/index.html")) }
async fn css() -> impl IntoResponse { ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], include_str!("../static/app.css")) }
async fn js() -> impl IntoResponse { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../static/app.js")) }
async fn production_js() -> impl IntoResponse { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../static/production.js")) }
async fn equipment_js() -> impl IntoResponse { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../static/equipment.js")) }
async fn cost_js() -> impl IntoResponse { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../static/cost.js")) }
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
    let mut bytes = [0u8; 32]; OsRng.fill_bytes(&mut bytes);
    let key: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let mut sessions = state.sessions.lock().map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "セッションエラー"))?;
    sessions.retain(|_, s| s.expires > Instant::now());
    if let Some(old) = token(&headers) { sessions.remove(old); }
    sessions.insert(key.clone(), Session { user_id: identity.user.user_id.clone(), expires: Instant::now() + Duration::from_secs(8 * 3600) });
    let cookie = HeaderValue::from_str(&format!("pcdt_session={key}; HttpOnly; SameSite=Strict; Path=/; Max-Age=28800")).map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "セッションエラー"))?;
    Ok(([(header::SET_COOKIE, cookie)], Json(identity)))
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
