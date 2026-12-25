//! リードタイムと Wafer 投入数の検索・設定。

use super::*;
use rust_decimal::Decimal;
use sqlx::Row;
use std::collections::{HashMap, HashSet};

#[derive(Deserialize)]
pub struct Filter { page: Option<String>, line_id: Option<String>, sb_id: Option<String>, pd_id: Option<String> }
#[derive(Serialize, sqlx::FromRow)]
pub struct Choice { line_id: String, sb_id: String, pd_id: String }
#[derive(Serialize, sqlx::FromRow)]
pub struct LeadList { line_id: String, sb_id: String, pd_id: String, design_rule_id: Option<String>, pd_category: Option<String>, lead_time_days: Option<String>, update_user_name: Option<String>, update_time: Option<String> }
#[derive(Clone, Serialize, sqlx::FromRow)]
pub struct LeadRow { step_num: i64, op_id: String, raw_hours: Option<String>, x_factor: Option<String>, product_last_day: Option<String>, update_user_name: Option<String>, update_time: Option<String> }
#[derive(Deserialize)]
pub struct LeadEdit { op_id: String, raw_hours: Option<String>, x_factor: Option<String>, original_raw_hours: Option<String>, original_x_factor: Option<String> }
#[derive(Deserialize)]
pub struct LeadSave { line_id: String, sb_id: String, pd_id: String, rows: Vec<LeadEdit> }
#[derive(Serialize)]
pub struct ForecastRow { pd_id: String, design_rule_id: Option<String>, pd_category: Option<String>, months: Vec<Option<i64>> }
#[derive(Deserialize)]
pub struct ForecastEdit { pd_id: String, months: Vec<Option<i64>>, original_months: Vec<Option<i64>> }
#[derive(Deserialize)]
pub struct ForecastSave { line_id: String, sb_id: String, rows: Vec<ForecastEdit> }

fn required(value: Option<&str>) -> Result<&str, ApiError> {
    value.filter(|s| !s.trim().is_empty() && s.len() <= 128).ok_or((StatusCode::BAD_REQUEST, "検索条件を入力してください"))
}
/// 十進数文字列を変換し、負の値と不正な形式を拒否する。
fn decimal(value: &Option<String>) -> Result<Option<Decimal>, ApiError> {
    match value {
        None => Ok(None),
        Some(s) => { let v = s.parse::<Decimal>().or_else(|_| Decimal::from_scientific(s)).map_err(|_| (StatusCode::BAD_REQUEST, "数値を確認してください"))?; if v.is_sign_negative() { return Err((StatusCode::BAD_REQUEST, "数値は 0 以上を入力してください")); } Ok(Some(v)) }
    }
}
/// 画面ごとに必要なライン・工程・機種の検索候補を返す。
pub async fn choices(State(state): State<AppState>, headers: HeaderMap, Query(filter): Query<Filter>) -> Result<Json<Vec<Choice>>, ApiError> {
    let page = required(filter.page.as_deref())?;
    if !["LeadTimeList", "LeadTimeSetting", "WfForecastMaster", "OpProcessTime", "PdRawProcessTime", "ProcessTimeStats"].contains(&page) { return Err((StatusCode::BAD_REQUEST, "対象画面が正しくありません")); }
    authorize(&state, &headers, page, false).await?;
    let table = if ["LeadTimeSetting", "OpProcessTime", "PdRawProcessTime", "ProcessTimeStats"].contains(&page) { "pd_traveler_plus" } else { "pd" };
    let sql = format!("SELECT DISTINCT line_id, sb_id, pd_id FROM {table} WHERE line_id IS NOT NULL AND sb_id IS NOT NULL AND pd_id IS NOT NULL {} ORDER BY line_id, sb_id, pd_id", if table == "pd" { "AND use_flag = 1" } else { "" });
    Ok(Json(sqlx::query_as::<_, Choice>(&sql).fetch_all(&state.pool).await.map_err(db_error)?))
}
/// 機種の先頭工程に対応するリードタイムを取得する。
pub async fn lead_list(State(state): State<AppState>, headers: HeaderMap, Query(filter): Query<Filter>) -> Result<Json<Vec<LeadList>>, ApiError> {
    authorize(&state, &headers, "LeadTimeList", false).await?;
    let line = filter.line_id.as_deref().unwrap_or(""); let sb = filter.sb_id.as_deref().unwrap_or("");
    let sql = "SELECT bb.line_id, bb.sb_id, bb.pd_id, dd.design_rule_id, dd.pd_category, CAST(bb.product_last_day AS CHAR) AS lead_time_days, COALESCE(NULLIF(TRIM(cc.user_name),''),NULLIF(bb.update_usr_id,'')) AS update_user_name, CAST(bb.update_time AS CHAR) AS update_time FROM (SELECT DISTINCT b.line_id, b.sb_id, b.pd_id, b.op_id FROM (SELECT line_id, sb_id, pd_id, MIN(step_num) AS step_num FROM pd_traveler_plus GROUP BY line_id, sb_id, pd_id) a JOIN pd_traveler_plus b ON a.line_id=b.line_id AND a.sb_id=b.sb_id AND a.pd_id=b.pd_id AND a.step_num=b.step_num) aa JOIN pd_time_chart bb ON bb.line_id=aa.line_id AND bb.sb_id=aa.sb_id AND bb.pd_id=aa.pd_id AND bb.op_id=aa.op_id LEFT JOIN user cc ON bb.update_usr_id=cc.user_id JOIN pd dd ON dd.line_id=bb.line_id AND dd.sb_id=bb.sb_id AND dd.pd_id=bb.pd_id WHERE (? = '' OR bb.line_id = ?) AND (? = '' OR bb.sb_id = ?) ORDER BY bb.line_id, bb.sb_id, bb.pd_id";
    Ok(Json(sqlx::query_as::<_, LeadList>(sql).bind(line).bind(line).bind(sb).bind(sb).fetch_all(&state.pool).await.map_err(db_error)?))
}
const LEAD_SQL: &str = "SELECT CAST(base.step_num AS SIGNED) AS step_num, base.op_id, CAST(chart.op_raw_process_time_hour AS CHAR) AS raw_hours, CAST(chart.x_factor AS CHAR) AS x_factor, CAST(chart.product_last_day AS CHAR) AS product_last_day, COALESCE(NULLIF(TRIM(usr.user_name),''),NULLIF(chart.update_usr_id,'')) AS update_user_name, CAST(chart.update_time AS CHAR) AS update_time FROM (SELECT line_id, sb_id, pd_id, op_id, MIN(step_num) AS step_num FROM pd_traveler_plus WHERE line_id = ? AND sb_id = ? AND pd_id = ? GROUP BY line_id, sb_id, pd_id, op_id) base LEFT JOIN pd_time_chart chart ON chart.line_id=base.line_id AND chart.sb_id=base.sb_id AND chart.pd_id=base.pd_id AND chart.op_id=base.op_id LEFT JOIN user usr ON usr.user_id=chart.update_usr_id ORDER BY base.step_num, base.op_id";
/// 指定機種の大工程ごとの設定を工程順に取得する。
pub async fn lead_setting(State(state): State<AppState>, headers: HeaderMap, Query(filter): Query<Filter>) -> Result<Json<Vec<LeadRow>>, ApiError> {
    authorize(&state, &headers, "LeadTimeSetting", false).await?;
    let (line, sb, pd) = (required(filter.line_id.as_deref())?, required(filter.sb_id.as_deref())?, required(filter.pd_id.as_deref())?);
    Ok(Json(sqlx::query_as::<_, LeadRow>(LEAD_SQL).bind(line).bind(sb).bind(pd).fetch_all(&state.pool).await.map_err(db_error)?))
}
/// 検索時の設定と工程一覧を照合し、リードタイム設定を一括更新する。
/// 最終工程から逆順に実加工時間 × X-Factor を累積し、24 で割って残日数を求める。
pub async fn save_lead_setting(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<LeadSave>) -> Result<StatusCode, ApiError> {
    let user = authorize(&state, &headers, "LeadTimeSetting", true).await?.user.user_id;
    let (line, sb, pd) = (required(Some(&input.line_id))?, required(Some(&input.sb_id))?, required(Some(&input.pd_id))?);
    if input.rows.is_empty() || input.rows.len() > 10000 { return Err((StatusCode::BAD_REQUEST, "更新対象を確認してください")); }
    let mut edits = HashMap::new();
    for row in &input.rows { if edits.insert(row.op_id.as_str(), (decimal(&row.raw_hours)?, decimal(&row.x_factor)?, decimal(&row.original_raw_hours)?, decimal(&row.original_x_factor)?)).is_some() { return Err((StatusCode::BAD_REQUEST, "工程が重複しています")); } }
    let mut tx = state.pool.begin().await.map_err(db_error)?;
    let locked = sqlx::query("SELECT op_id, CAST(op_raw_process_time_hour AS CHAR) AS raw_hours, CAST(x_factor AS CHAR) AS x_factor FROM pd_time_chart WHERE line_id=? AND sb_id=? AND pd_id=? FOR UPDATE").bind(line).bind(sb).bind(pd).fetch_all(&mut *tx).await.map_err(db_error)?;
    let mut current = HashMap::new();
    for row in locked { let id: String = row.try_get("op_id").map_err(db_error)?; let raw: Option<String> = row.try_get("raw_hours").map_err(db_error)?; let factor: Option<String> = row.try_get("x_factor").map_err(db_error)?; current.insert(id, (decimal(&raw)?, decimal(&factor)?)); }
    for (id, (_, _, original_raw, original_factor)) in &edits { if current.get(*id).copied().unwrap_or((None, None)) != (*original_raw, *original_factor) { return Err((StatusCode::CONFLICT, "リードタイムが他で更新されました。再検索してください")); } }
    let rows = sqlx::query_as::<_, LeadRow>(LEAD_SQL).bind(line).bind(sb).bind(pd).fetch_all(&mut *tx).await.map_err(db_error)?;
    if rows.len() != edits.len() || rows.iter().any(|r| !edits.contains_key(r.op_id.as_str())) { return Err((StatusCode::CONFLICT, "工程一覧が変更されました。再検索してください")); }
    let mut cumulative = Decimal::ZERO;
    for row in rows.iter().rev() {
        let (raw, factor, _, _) = edits[row.op_id.as_str()];
        let product = raw.unwrap_or_default().checked_mul(factor.unwrap_or_default()).ok_or((StatusCode::BAD_REQUEST, "数値が大きすぎます"))?;
        cumulative = cumulative.checked_add(product).ok_or((StatusCode::BAD_REQUEST, "数値が大きすぎます"))?;
        let days = cumulative / Decimal::from(24);
        sqlx::query("INSERT INTO pd_time_chart (line_id,sb_id,pd_id,op_id,op_raw_process_time_hour,x_factor,product_last_day,update_time,update_usr_id) VALUES (?,?,?,?,?,?,?,TIMESTAMPADD(HOUR,9,UTC_TIMESTAMP()),?) ON DUPLICATE KEY UPDATE op_raw_process_time_hour=VALUES(op_raw_process_time_hour),x_factor=VALUES(x_factor),product_last_day=VALUES(product_last_day),update_time=TIMESTAMPADD(HOUR,9,UTC_TIMESTAMP()),update_usr_id=VALUES(update_usr_id)")
            .bind(line).bind(sb).bind(pd).bind(&row.op_id).bind(raw).bind(factor).bind(days).bind(&user).execute(&mut *tx).await.map_err(db_error)?;
    }
    tx.commit().await.map_err(db_error)?; Ok(StatusCode::NO_CONTENT)
}
// 会計年度の表示順に合わせ、４月から翌年３月の順で扱う。
const MONTHS: [i32; 12] = [4,5,6,7,8,9,10,11,12,1,2,3];
/// 使用中の機種ごとに、月別の Wafer 投入数を横持ちで返す。
pub async fn forecast(State(state): State<AppState>, headers: HeaderMap, Query(filter): Query<Filter>) -> Result<Json<Vec<ForecastRow>>, ApiError> {
    authorize(&state, &headers, "WfForecastMaster", false).await?;
    let (line, sb) = (required(filter.line_id.as_deref())?, required(filter.sb_id.as_deref())?);
    let expressions = MONTHS.iter().map(|m| format!("CAST(MAX(CASE WHEN f.month = {m} THEN f.wf_input END) AS SIGNED)")).collect::<Vec<_>>().join(", ");
    let sql = format!("SELECT p.pd_id, p.design_rule_id, p.pd_category, {expressions} FROM pd p LEFT JOIN wf_forecast f ON f.line_id=p.line_id AND f.sb_id=p.sb_id AND f.pd_id=p.pd_id WHERE p.use_flag=1 AND p.line_id=? AND p.sb_id=? GROUP BY p.line_id,p.sb_id,p.pd_id,p.design_rule_id,p.pd_category ORDER BY p.design_rule_id,p.pd_category,p.pd_id");
    let rows = sqlx::query(&sql).bind(line).bind(sb).fetch_all(&state.pool).await.map_err(db_error)?;
    let mut result = Vec::with_capacity(rows.len());
    for row in rows { let months = (3..15).map(|i| row.try_get::<Option<i64>, _>(i)).collect::<Result<Vec<_>,_>>().map_err(db_error)?; result.push(ForecastRow { pd_id: row.try_get(0).map_err(db_error)?, design_rule_id: row.try_get(1).map_err(db_error)?, pd_category: row.try_get(2).map_err(db_error)?, months }); }
    Ok(Json(result))
}
/// 変更された機種のみ月別投入数を置換する。
/// 変更前の値を DB と照合し、他者の更新や重複データがあれば保存しない。
pub async fn save_forecast(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<ForecastSave>) -> Result<StatusCode, ApiError> {
    let user = authorize(&state, &headers, "WfForecastMaster", true).await?.user.user_id;
    let (line, sb) = (required(Some(&input.line_id))?, required(Some(&input.sb_id))?);
    if input.rows.is_empty() || input.rows.len() > 10000 { return Err((StatusCode::BAD_REQUEST, "更新対象を確認してください")); }
    let mut unique = HashSet::new();
    for row in &input.rows { if row.pd_id.trim().is_empty() || !unique.insert(&row.pd_id) || row.months.len() != 12 || row.original_months.len() != 12 || row.months.iter().flatten().any(|v| *v < 0 || *v > i32::MAX as i64) { return Err((StatusCode::BAD_REQUEST, "機種または月別投入数を確認してください")); } }
    let mut tx = state.pool.begin().await.map_err(db_error)?;
    for row in &input.rows {
        let valid: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM pd WHERE line_id=? AND sb_id=? AND pd_id=? AND use_flag=1").bind(line).bind(sb).bind(&row.pd_id).fetch_one(&mut *tx).await.map_err(db_error)?;
        if valid == 0 { return Err((StatusCode::CONFLICT, "機種が変更されました。再検索してください")); }
        let existing = sqlx::query("SELECT CAST(month AS SIGNED) AS month, CAST(wf_input AS SIGNED) AS wf_input FROM wf_forecast WHERE line_id=? AND sb_id=? AND pd_id=? AND month BETWEEN 1 AND 12 FOR UPDATE").bind(line).bind(sb).bind(&row.pd_id).fetch_all(&mut *tx).await.map_err(db_error)?;
        let mut current = vec![None; 12]; let mut seen = HashSet::new();
        for item in existing {
            let month: i64 = item.try_get("month").map_err(db_error)?;
            let value: Option<i64> = item.try_get("wf_input").map_err(db_error)?;
            if !seen.insert(month) { return Err((StatusCode::CONFLICT, "月別データが重複しています")); }
            if let Some(index) = MONTHS.iter().position(|m| i64::from(*m) == month) { current[index] = value; }
        }
        if current != row.original_months { return Err((StatusCode::CONFLICT, "投入数が他で更新されました。再検索してください")); }
        sqlx::query("DELETE FROM wf_forecast WHERE line_id=? AND sb_id=? AND pd_id=? AND month BETWEEN 1 AND 12").bind(line).bind(sb).bind(&row.pd_id).execute(&mut *tx).await.map_err(db_error)?;
        for (month, value) in MONTHS.iter().zip(&row.months) { if let Some(value) = value { sqlx::query("INSERT INTO wf_forecast (line_id,sb_id,pd_id,month,wf_input,update_time,update_usr_id) VALUES (?,?,?,?,?,TIMESTAMPADD(HOUR,9,UTC_TIMESTAMP()),?)").bind(line).bind(sb).bind(&row.pd_id).bind(month).bind(value).bind(&user).execute(&mut *tx).await.map_err(db_error)?; } }
    }
    tx.commit().await.map_err(db_error)?; Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decimal_input_validation() {
        assert_eq!(decimal(&Some("1.25".into())).unwrap(), Some("1.25".parse().unwrap()));
        assert_eq!(decimal(&Some("1e-7".into())).unwrap(), Some("0.0000001".parse().unwrap()));
        assert!(decimal(&Some("-1".into())).is_err());
        assert!(decimal(&Some("abc".into())).is_err());
        assert_eq!(decimal(&None).unwrap(), None);
    }
    #[tokio::test]
    #[ignore = "開発用 MySQL が必要です"]
    async fn production_read_queries() {
        dotenvy::dotenv().ok();
        let pool = MySqlPoolOptions::new().connect(&env::var("DATABASE_URL").unwrap()).await.unwrap();
        let state = AppState { pool, sessions: Arc::new(Mutex::new(HashMap::new())) };
        for page in ["LeadTimeList", "LeadTimeSetting", "WfForecastMaster"] {
            let user_id: String = sqlx::query_scalar("SELECT U.user_id FROM user U JOIN role R ON U.role_name=R.roleName JOIN role_menu RM ON RM.roleName=R.roleName JOIN menu M ON M.menu_id=RM.menu_id WHERE LOWER(TRIM(BOTH '/' FROM M.path))=LOWER(?) LIMIT 1").bind(page).fetch_one(&state.pool).await.unwrap();
            let response = login(State(state.clone()), HeaderMap::new(), Json(Login { user_id })).await.unwrap().into_response();
            let cookie = response.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap();
            let mut headers = HeaderMap::new(); headers.insert(header::COOKIE, HeaderValue::from_str(cookie).unwrap());
            let available = choices(State(state.clone()), headers.clone(), Query(Filter { page: Some(page.into()), line_id: None, sb_id: None, pd_id: None })).await.unwrap().0;
            let selected = available.first().expect("検索条件が必要です");
            let filter = Filter { page: None, line_id: Some(selected.line_id.clone()), sb_id: Some(selected.sb_id.clone()), pd_id: Some(selected.pd_id.clone()) };
            match page {
                "LeadTimeList" => { let _ = lead_list(State(state.clone()), headers, Query(filter)).await.unwrap(); },
                "LeadTimeSetting" => { let _ = lead_setting(State(state.clone()), headers, Query(filter)).await.unwrap(); },
                _ => { let _ = forecast(State(state.clone()), headers, Query(filter)).await.unwrap(); },
            }
        }
    }
}
