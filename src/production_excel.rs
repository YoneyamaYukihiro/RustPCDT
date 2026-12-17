//! リードタイム設定・Wafer 投入数設定の Excel 入出力。
use super::*;
use axum::{body::Body, extract::Multipart};
use calamine::{Data, Reader, Xlsx};
use rust_decimal::{prelude::ToPrimitive, Decimal};
use rust_xlsxwriter::{Workbook, Worksheet, XlsxError};
use std::{collections::HashSet, io::Cursor};

const LEAD_HEADERS: [&str; 5] = ["No.", "大工程", "実加工時間(H)", "X-Factor", "処理時間(H)"];
const FORECAST_HEADERS: [&str; 17] = ["line_id", "sb_id", "design_rule_id", "pd_category", "pd_id", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月", "1月", "2月", "3月"];
const BAD_EXCEL: ApiError = (StatusCode::BAD_REQUEST, "Excel のシート、検索条件または入力値が正しくありません。出力したファイルを確認してください。");

#[derive(Serialize, Deserialize)]
pub(super) struct LeadExcel { line_id: String, sb_id: String, pd_id: String, rows: Vec<LeadExcelRow> }
#[derive(Serialize, Deserialize)]
struct LeadExcelRow { op_id: String, raw_hours: Option<String>, x_factor: Option<String> }
#[derive(Serialize, Deserialize)]
pub(super) struct ForecastExcel { line_id: String, sb_id: String, rows: Vec<ForecastExcelRow> }
#[derive(Serialize, Deserialize)]
struct ForecastExcelRow { pd_id: String, design_rule_id: Option<String>, pd_category: Option<String>, months: Vec<Option<i64>> }

fn valid_key(value: &str) -> bool { !value.trim().is_empty() && value == value.trim() && value.len() <= 128 }
fn valid_decimal(value: &Option<String>) -> bool {
    value.as_ref().map(|v| v.parse::<Decimal>().or_else(|_| Decimal::from_scientific(v)).is_ok_and(|n| !n.is_sign_negative())).unwrap_or(true)
}
fn validate_lead(data: &LeadExcel) -> Result<(), ApiError> {
    let mut keys = HashSet::new();
    if !valid_key(&data.line_id) || !valid_key(&data.sb_id) || !valid_key(&data.pd_id) || data.rows.is_empty() || data.rows.len() > 10_000 || data.rows.iter().any(|r| !valid_key(&r.op_id) || !keys.insert(&r.op_id) || !valid_decimal(&r.raw_hours) || !valid_decimal(&r.x_factor)) { return Err(BAD_EXCEL); }
    Ok(())
}
fn validate_forecast(data: &ForecastExcel) -> Result<(), ApiError> {
    let mut keys = HashSet::new();
    if !valid_key(&data.line_id) || !valid_key(&data.sb_id) || data.rows.is_empty() || data.rows.len() > 10_000 || data.rows.iter().any(|r| !valid_key(&r.pd_id) || !keys.insert(&r.pd_id) || r.months.len() != 12 || r.months.iter().flatten().any(|n| *n < 0 || *n > i32::MAX as i64)) { return Err(BAD_EXCEL); }
    Ok(())
}
fn xlsx_error(error: XlsxError) -> ApiError { tracing::error!(%error, "Excel 出力に失敗しました"); (StatusCode::INTERNAL_SERVER_ERROR, "Excel を出力できません") }
fn header_row(sheet: &mut Worksheet, headers: &[&str]) -> Result<(), ApiError> {
    for (i, header) in headers.iter().enumerate() { sheet.write_string(0, i as u16, *header).map_err(xlsx_error)?; }
    sheet.set_freeze_panes(1, 0).map_err(xlsx_error)?;
    Ok(())
}
fn write_decimal(sheet: &mut Worksheet, row: u32, col: u16, value: &Option<String>) -> Result<(), ApiError> {
    if let Some(value) = value {
        let decimal = value.parse::<Decimal>().or_else(|_| Decimal::from_scientific(value)).map_err(|_| BAD_EXCEL)?;
        if decimal.normalize().mantissa().unsigned_abs().to_string().len() > 15 { sheet.write_string(row, col, decimal.to_string()).map_err(xlsx_error)?; }
        else { sheet.write_number(row, col, decimal.to_f64().ok_or(BAD_EXCEL)?).map_err(xlsx_error)?; }
    }
    Ok(())
}
fn lead_workbook(data: &LeadExcel) -> Result<Vec<u8>, ApiError> {
    validate_lead(data)?;
    let mut workbook = Workbook::new();
    let summary = workbook.add_worksheet(); summary.set_name("Summary").map_err(xlsx_error)?;
    summary.write_string(0, 0, "リードタイム設定サマリ").map_err(xlsx_error)?;
    for (row, label, value) in [(2, "ライン", &data.line_id), (3, "工程", &data.sb_id), (4, "機種", &data.pd_id)] { summary.write_string(row, 0, label).map_err(xlsx_error)?; summary.write_string(row, 1, value).map_err(xlsx_error)?; }
    let sheet = workbook.add_worksheet(); sheet.set_name("Detail").map_err(xlsx_error)?; header_row(sheet, &LEAD_HEADERS)?;
    for (i, item) in data.rows.iter().enumerate() {
        let row = (i + 1) as u32;
        sheet.write_number(row, 0, row as f64).map_err(xlsx_error)?; sheet.write_string(row, 1, &item.op_id).map_err(xlsx_error)?;
        write_decimal(sheet, row, 2, &item.raw_hours)?; write_decimal(sheet, row, 3, &item.x_factor)?;
        if let (Some(a), Some(b)) = (&item.raw_hours, &item.x_factor) {
            let a = a.parse::<Decimal>().or_else(|_| Decimal::from_scientific(a)).map_err(|_| BAD_EXCEL)?;
            let b = b.parse::<Decimal>().or_else(|_| Decimal::from_scientific(b)).map_err(|_| BAD_EXCEL)?;
            let product = a.checked_mul(b).ok_or(BAD_EXCEL)?.to_string(); write_decimal(sheet, row, 4, &Some(product))?;
        }
    }
    workbook.save_to_buffer().map_err(xlsx_error)
}
fn forecast_workbook(data: &ForecastExcel) -> Result<Vec<u8>, ApiError> {
    validate_forecast(data)?;
    let mut workbook = Workbook::new();
    let summary = workbook.add_worksheet(); summary.set_name("Summary").map_err(xlsx_error)?;
    for (row, label, value) in [(0, "line_id", &data.line_id), (1, "sb_id", &data.sb_id)] { summary.write_string(row, 0, label).map_err(xlsx_error)?; summary.write_string(row, 1, value).map_err(xlsx_error)?; }
    let sheet = workbook.add_worksheet(); sheet.set_name("WfForecast").map_err(xlsx_error)?; header_row(sheet, &FORECAST_HEADERS)?;
    for (i, item) in data.rows.iter().enumerate() {
        let row = (i + 1) as u32;
        for (col, value) in [(0, Some(&data.line_id)), (1, Some(&data.sb_id)), (2, item.design_rule_id.as_ref()), (3, item.pd_category.as_ref()), (4, Some(&item.pd_id))] { if let Some(value) = value { sheet.write_string(row, col, value).map_err(xlsx_error)?; } }
        for (col, value) in item.months.iter().enumerate() { if let Some(value) = value { sheet.write_number(row, (col + 5) as u16, *value as f64).map_err(xlsx_error)?; } }
    }
    workbook.save_to_buffer().map_err(xlsx_error)
}
fn excel_response(bytes: Vec<u8>, name: &'static str) -> Result<Response, ApiError> {
    Response::builder().status(StatusCode::OK).header(header::CONTENT_TYPE, "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet").header(header::CONTENT_DISPOSITION, name).body(Body::from(bytes)).map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "Excel を出力できません"))
}
pub(super) async fn export_lead(State(state): State<AppState>, headers: HeaderMap, Json(data): Json<LeadExcel>) -> Result<Response, ApiError> {
    authorize(&state, &headers, "LeadTimeSetting", false).await?;
    excel_response(lead_workbook(&data)?, "attachment; filename=lead_time_setting.xlsx")
}
pub(super) async fn export_forecast(State(state): State<AppState>, headers: HeaderMap, Json(data): Json<ForecastExcel>) -> Result<Response, ApiError> {
    authorize(&state, &headers, "WfForecastMaster", false).await?;
    excel_response(forecast_workbook(&data)?, "attachment; filename=wf_forecast.xlsx")
}
async fn read_upload(mut multipart: Multipart) -> Result<Vec<u8>, ApiError> {
    let field = multipart.next_field().await.map_err(|_| BAD_EXCEL)?.ok_or(BAD_EXCEL)?;
    if field.name() != Some("file") { return Err(BAD_EXCEL); }
    let bytes = field.bytes().await.map_err(|_| BAD_EXCEL)?;
    if bytes.len() > 10 * 1024 * 1024 || multipart.next_field().await.map_err(|_| BAD_EXCEL)?.is_some() { return Err(BAD_EXCEL); }
    Ok(bytes.to_vec())
}
fn text_cell(cell: Option<&Data>) -> String { cell.unwrap_or(&Data::Empty).to_string().trim().to_owned() }
fn header_matches(row: &[Data], expected: &[&str]) -> bool { expected.iter().enumerate().all(|(i, name)| text_cell(row.get(i)).eq_ignore_ascii_case(name)) }
fn parse_lead(bytes: &[u8]) -> Result<LeadExcel, ApiError> {
    let mut workbook: Xlsx<_> = Xlsx::new(Cursor::new(bytes)).map_err(|_| BAD_EXCEL)?;
    let summary = workbook.worksheet_range("Summary").map_err(|_| BAD_EXCEL)?;
    let mut data = LeadExcel { line_id: text_cell(summary.get_value((2, 1))), sb_id: text_cell(summary.get_value((3, 1))), pd_id: text_cell(summary.get_value((4, 1))), rows: Vec::new() };
    let sheet = workbook.worksheet_range("Detail").map_err(|_| BAD_EXCEL)?;
    let mut rows = sheet.rows(); if !header_matches(rows.next().ok_or(BAD_EXCEL)?, &LEAD_HEADERS) { return Err(BAD_EXCEL); }
    for row in rows {
        let op_id = text_cell(row.get(1)); if op_id.is_empty() { continue; }
        let value = |i| { let s = text_cell(row.get(i)); if s.is_empty() { None } else { Some(s) } };
        data.rows.push(LeadExcelRow { op_id, raw_hours: value(2), x_factor: value(3) });
    }
    validate_lead(&data)?; Ok(data)
}
fn parse_forecast(bytes: &[u8]) -> Result<ForecastExcel, ApiError> {
    let mut workbook: Xlsx<_> = Xlsx::new(Cursor::new(bytes)).map_err(|_| BAD_EXCEL)?;
    let summary = workbook.worksheet_range("Summary").map_err(|_| BAD_EXCEL)?;
    let mut data = ForecastExcel { line_id: text_cell(summary.get_value((0, 1))), sb_id: text_cell(summary.get_value((1, 1))), rows: Vec::new() };
    let sheet = workbook.worksheet_range("WfForecast").map_err(|_| BAD_EXCEL)?;
    let mut rows = sheet.rows(); if !header_matches(rows.next().ok_or(BAD_EXCEL)?, &FORECAST_HEADERS) { return Err(BAD_EXCEL); }
    for row in rows {
        let pd_id = text_cell(row.get(4)); if pd_id.is_empty() { continue; }
        if text_cell(row.first()) != data.line_id || text_cell(row.get(1)) != data.sb_id { return Err(BAD_EXCEL); }
        let optional = |i| { let s = text_cell(row.get(i)); if s.is_empty() { None } else { Some(s) } };
        let mut months = Vec::with_capacity(12);
        for i in 5..17 { let value = text_cell(row.get(i)); months.push(if value.is_empty() { None } else { Some(value.parse::<i64>().map_err(|_| BAD_EXCEL)?) }); }
        data.rows.push(ForecastExcelRow { pd_id, design_rule_id: optional(2), pd_category: optional(3), months });
    }
    validate_forecast(&data)?; Ok(data)
}
pub(super) async fn preview_lead(State(state): State<AppState>, headers: HeaderMap, multipart: Multipart) -> Result<Json<LeadExcel>, ApiError> {
    authorize(&state, &headers, "LeadTimeSetting", true).await?; Ok(Json(parse_lead(&read_upload(multipart).await?)?))
}
pub(super) async fn preview_forecast(State(state): State<AppState>, headers: HeaderMap, multipart: Multipart) -> Result<Json<ForecastExcel>, ApiError> {
    authorize(&state, &headers, "WfForecastMaster", true).await?; Ok(Json(parse_forecast(&read_upload(multipart).await?)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lead_and_forecast_excel_roundtrip_and_validation() {
        let lead = LeadExcel { line_id:"H1".into(), sb_id:"1A0".into(), pd_id:"001".into(), rows:vec![LeadExcelRow { op_id:"OP01".into(), raw_hours:Some("1.25".into()), x_factor:Some("2".into()) }] };
        let result = parse_lead(&lead_workbook(&lead).unwrap()).unwrap();
        assert_eq!(result.pd_id, "001"); assert_eq!(result.rows[0].raw_hours.as_deref(), Some("1.25"));
        let forecast = ForecastExcel { line_id:"H1".into(), sb_id:"1A0".into(), rows:vec![ForecastExcelRow { pd_id:"001".into(), design_rule_id:None, pd_category:None, months:vec![Some(20); 12] }] };
        let result = parse_forecast(&forecast_workbook(&forecast).unwrap()).unwrap();
        assert_eq!(result.rows[0].pd_id, "001"); assert_eq!(result.rows[0].months, vec![Some(20); 12]);
        assert!(parse_forecast(b"not xlsx").is_err());
        let invalid = LeadExcel { rows:vec![LeadExcelRow { op_id:"OP".into(), raw_hours:Some("-1".into()), x_factor:None }], ..lead };
        assert!(lead_workbook(&invalid).is_err());
        let invalid = ForecastExcel { rows:vec![ForecastExcelRow { pd_id:"x".into(), design_rule_id:None, pd_category:None, months:vec![Some(-1); 12] }], ..forecast };
        assert!(forecast_workbook(&invalid).is_err());
    }

    #[tokio::test]
    #[ignore = "開発用 MySQL が必要です"]
    async fn excel_routes_check_permissions_and_roundtrip_files() {
        use tower::ServiceExt;
        dotenvy::dotenv().ok();
        let pool = MySqlPoolOptions::new().connect(&env::var("DATABASE_URL").unwrap()).await.unwrap();
        let state = AppState { pool, sessions: Arc::new(Mutex::new(HashMap::new())) };
        let app = Router::new().route("/lead/excel", post(export_lead)).route("/lead/preview", post(preview_lead))
            .route("/forecast/excel", post(export_forecast)).route("/forecast/preview", post(preview_forecast)).with_state(state.clone());
        for (page, route, payload) in [
            ("LeadTimeSetting", "lead", serde_json::json!({"line_id":"H1", "sb_id":"1A0", "pd_id":"001", "rows":[{"op_id":"OP1", "raw_hours":"1.25", "x_factor":"2"}]})),
            ("WfForecastMaster", "forecast", serde_json::json!({"line_id":"H1", "sb_id":"1A0", "rows":[{"pd_id":"001", "design_rule_id":null, "pd_category":null, "months":[1,2,3,4,5,6,7,8,9,10,11,12]}]})),
        ] {
            let user: String = sqlx::query_scalar("SELECT U.user_id FROM user U JOIN role R ON U.role_name=R.roleName JOIN role_menu RM ON RM.roleName=R.roleName JOIN menu M ON M.menu_id=RM.menu_id WHERE R.save_authority_flag=1 AND LOWER(TRIM(BOTH '/' FROM M.path))=LOWER(?) LIMIT 1")
                .bind(page).fetch_one(&state.pool).await.expect("画面の保存権限を持つテストユーザーが必要です");
            let login_response = login(State(state.clone()), HeaderMap::new(), Json(Login { user_id:user })).await.unwrap().into_response();
            let cookie = login_response.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap();
            let request = axum::http::Request::builder().method("POST").uri(format!("/{route}/excel")).header(header::CONTENT_TYPE,"application/json").header(header::COOKIE,cookie).body(Body::from(payload.to_string())).unwrap();
            let response = app.clone().oneshot(request).await.unwrap(); assert_eq!(response.status(), StatusCode::OK);
            let excel = axum::body::to_bytes(response.into_body(), 5_000_000).await.unwrap();
            let mut body = b"--boundary\r\nContent-Disposition: form-data; name=\"file\"; filename=\"test.xlsx\"\r\nContent-Type: application/octet-stream\r\n\r\n".to_vec();
            body.extend_from_slice(&excel); body.extend_from_slice(b"\r\n--boundary--\r\n");
            let request = axum::http::Request::builder().method("POST").uri(format!("/{route}/preview")).header(header::CONTENT_TYPE,"multipart/form-data; boundary=boundary").header(header::COOKIE,cookie).body(Body::from(body.clone())).unwrap();
            let response = app.clone().oneshot(request).await.unwrap(); assert_eq!(response.status(), StatusCode::OK);
            let bytes = axum::body::to_bytes(response.into_body(), 100_000).await.unwrap();
            let preview: serde_json::Value = serde_json::from_slice(&bytes).unwrap(); assert_eq!(preview["line_id"], "H1"); assert_eq!(preview["rows"].as_array().unwrap().len(), 1);
            let request = axum::http::Request::builder().method("POST").uri(format!("/{route}/preview")).header(header::CONTENT_TYPE,"multipart/form-data; boundary=boundary").body(Body::from(body)).unwrap();
            assert_eq!(app.clone().oneshot(request).await.unwrap().status(), StatusCode::UNAUTHORIZED);
        }
    }
}
