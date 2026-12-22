//! 大工程ごとの実績処理時間集計と Excel 出力。
use super::*;
use rust_decimal::{prelude::ToPrimitive, Decimal};
use rust_xlsxwriter::Workbook;

#[derive(Clone, Deserialize)]
pub struct Filter { line_id: String, sb_id: String, pd_id: String, start_date: String, end_date: String }
#[derive(Serialize, Deserialize, sqlx::FromRow)]
pub struct Row { step_num: i64, op_id: String, work_avg: String, work_min: String, work_max: String, wait_avg: String, wait_min: String, wait_max: String, process_count: i64 }
#[derive(Serialize, Deserialize)]
pub struct ResultData { rows: Vec<Row>, lead_days: String }
#[derive(Deserialize)]
pub struct ExcelInput { filter: Filter, data: ResultData, line_name: String, sb_name: String }

pub(super) fn date(s: &str) -> Option<time::Date> {
    if s.len() != 10 || s.as_bytes().get(4) != Some(&b'-') || s.as_bytes().get(7) != Some(&b'-') { return None; }
    let year: i32 = s.get(..4)?.parse().ok()?;
    if !(1900..=9998).contains(&year) { return None; }
    let month = time::Month::try_from(s.get(5..7)?.parse::<u8>().ok()?).ok()?;
    time::Date::from_calendar_date(year, month, s.get(8..10)?.parse().ok()?).ok()
}
fn validate(f: &Filter) -> Result<(), ApiError> {
    if [&f.line_id,&f.sb_id,&f.pd_id].iter().any(|v| v.trim().is_empty() || v.len()>128) { return Err((StatusCode::BAD_REQUEST,"検索条件を選択してください")); }
    match (date(&f.start_date), date(&f.end_date)) { (Some(a),Some(b)) if a<=b => Ok(()), _ => Err((StatusCode::BAD_REQUEST,"集計期間を確認してください")) }
}
const SQL: &str = "SELECT CAST(MIN(t.step_num) AS SIGNED) step_num,t.op_id, CAST(SUM(COALESCE(a.work_avg,0))/60 AS CHAR) work_avg,CAST(SUM(COALESCE(a.work_min,0))/60 AS CHAR) work_min,CAST(SUM(COALESCE(a.work_max,0))/60 AS CHAR) work_max,CAST(SUM(COALESCE(a.wait_avg,0))/60 AS CHAR) wait_avg,CAST(SUM(COALESCE(a.wait_min,0))/60 AS CHAR) wait_min,CAST(SUM(COALESCE(a.wait_max,0))/60 AS CHAR) wait_max,CAST(SUM(COALESCE(a.process_count,0)) AS SIGNED) process_count FROM (SELECT DISTINCT step_num,op_id,step_id FROM pd_traveler_plus WHERE line_id=? AND sb_id=? AND pd_id=?) t LEFT JOIN (SELECT op_id,step_id,AVG(work_time_min) work_avg,MIN(work_time_min) work_min,MAX(work_time_min) work_max,AVG(work_wait_time_min) wait_avg,MIN(work_wait_time_min) wait_min,MAX(work_wait_time_min) wait_max,COUNT(*) process_count FROM real_process_time WHERE line_id=? AND sb_id=? AND pd_id=? AND flow_class IN ('PR','ES') AND lot_flow_type IS NULL AND lot_recipe_flag IN (0,1) AND auto_work_flag=1 AND auto_proc_flag=1 AND work_end>=? AND work_end<DATE_ADD(?,INTERVAL 1 DAY) GROUP BY op_id,step_id) a ON a.op_id=t.op_id AND a.step_id=t.step_id GROUP BY t.op_id ORDER BY MIN(t.step_num),t.op_id";

pub async fn calculate(State(state): State<AppState>, headers: HeaderMap, Query(f): Query<Filter>) -> Result<Json<ResultData>, ApiError> {
    authorize(&state,&headers,"OpProcessTime",false).await?; validate(&f)?;
    let rows: Vec<Row> = sqlx::query_as(SQL).bind(&f.line_id).bind(&f.sb_id).bind(&f.pd_id).bind(&f.line_id).bind(&f.sb_id).bind(&f.pd_id).bind(&f.start_date).bind(&f.end_date).fetch_all(&state.pool).await.map_err(db_error)?;
    let mut hours = Decimal::ZERO;
    for r in &rows { for v in [&r.work_avg,&r.wait_avg] { hours += v.parse::<Decimal>().map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR,"集計値を読み取れません"))?; } }
    Ok(Json(ResultData { rows, lead_days: (hours / Decimal::from(24)).to_string() }))
}
fn xlsx_error(e: rust_xlsxwriter::XlsxError) -> ApiError { tracing::error!(%e,"Excel 出力失敗"); (StatusCode::INTERNAL_SERVER_ERROR,"Excel を出力できません") }
fn workbook(input: &ExcelInput) -> Result<Vec<u8>, ApiError> {
    validate(&input.filter)?;
    if input.data.rows.len()>10000 || input.line_name.len()>256 || input.sb_name.len()>256 { return Err((StatusCode::BAD_REQUEST,"出力内容を確認してください")); }
    let mut book=Workbook::new(); let sheet=book.add_worksheet(); sheet.set_name("Sheet1").map_err(xlsx_error)?;
    let headers=["No.","工場ライン","工程","機種","大工程","加工時間Ave[hr]","加工時間Min[hr]","加工時間Max[hr]","待ち時間Ave[hr]","待ち時間Min[hr]","待ち時間Max[hr]","サンプル数","集計開始日","集計終了日"];
    for (i,h) in headers.iter().enumerate() { sheet.write_string(0,i as u16,*h).map_err(xlsx_error)?; }
    for (i,r) in input.data.rows.iter().enumerate() {
        let n=(i+1) as u32; sheet.write_number(n,0,n as f64).map_err(xlsx_error)?;
        for (col,s) in [(1,&input.line_name),(2,&input.sb_name),(3,&input.filter.pd_id),(4,&r.op_id),(12,&input.filter.start_date),(13,&input.filter.end_date)] { sheet.write_string(n,col,s).map_err(xlsx_error)?; }
        for (col,s) in [&r.work_avg,&r.work_min,&r.work_max,&r.wait_avg,&r.wait_min,&r.wait_max].iter().enumerate() {
            let value=s.parse::<Decimal>().map_err(|_| (StatusCode::BAD_REQUEST,"出力する数値が正しくありません"))?;
            if value.normalize().mantissa().unsigned_abs().to_string().len()>15 { sheet.write_string(n,(col+5) as u16,s.as_str()).map_err(xlsx_error)?; } else { sheet.write_number(n,(col+5) as u16,value.to_f64().ok_or((StatusCode::BAD_REQUEST,"出力する数値が正しくありません"))?).map_err(xlsx_error)?; }
        }
        sheet.write_number(n,11,r.process_count as f64).map_err(xlsx_error)?;
    }
    book.save_to_buffer().map_err(xlsx_error)
}
pub async fn excel(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<ExcelInput>) -> Result<Response, ApiError> {
    authorize(&state,&headers,"OpProcessTime",false).await?;
    Ok(([(header::CONTENT_TYPE,"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),(header::CONTENT_DISPOSITION,"attachment; filename=OpProcessTime.xlsx")],workbook(&input)?).into_response())
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn dates_validate_calendar_and_order(){ assert!(date("2024-02-29").is_some()); assert!(date("2025-02-29").is_none()); let f=Filter{line_id:"L".into(),sb_id:"S".into(),pd_id:"P".into(),start_date:"2026-02-02".into(),end_date:"2026-02-01".into()}; assert!(validate(&f).is_err()); }
    #[test] fn excel_preserves_legacy_columns() {
        use calamine::{Reader, Xlsx};
        let input=ExcelInput{filter:Filter{line_id:"L".into(),sb_id:"S".into(),pd_id:"001".into(),start_date:"2026-01-01".into(),end_date:"2026-01-31".into()},line_name:"ライン".into(),sb_name:"工程".into(),data:ResultData{lead_days:"0".into(),rows:vec![Row{step_num:1,op_id:"A".into(),work_avg:"1.2".into(),work_min:"1".into(),work_max:"2".into(),wait_avg:"0".into(),wait_min:"0".into(),wait_max:"0".into(),process_count:3}]}};
        let mut book:Xlsx<_>=Xlsx::new(std::io::Cursor::new(workbook(&input).unwrap())).unwrap(); let sheet=book.worksheet_range("Sheet1").unwrap(); assert_eq!(sheet.get_value((0,4)).unwrap().to_string(),"大工程"); assert_eq!(sheet.get_value((1,3)).unwrap().to_string(),"001"); assert_eq!(sheet.get_value((1,11)).unwrap().to_string(),"3");
    }
    #[tokio::test] #[ignore = "開発用 MySQL が必要です"] async fn reads_actual_database() {
        dotenvy::dotenv().ok(); let pool=MySqlPoolOptions::new().connect(&env::var("DATABASE_URL").unwrap()).await.unwrap(); let state=AppState{pool,sessions:Arc::new(Mutex::new(HashMap::new()))};
        let user_id:String=sqlx::query_scalar("SELECT U.user_id FROM user U JOIN role R ON U.role_name=R.roleName JOIN role_menu RM ON RM.roleName=R.roleName JOIN menu M ON M.menu_id=RM.menu_id WHERE LOWER(TRIM(BOTH '/' FROM M.path))='opprocesstime' LIMIT 1").fetch_one(&state.pool).await.unwrap();
        let response=login(State(state.clone()),HeaderMap::new(),Json(Login{user_id})).await.unwrap().into_response(); let cookie=response.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap(); let mut headers=HeaderMap::new(); headers.insert(header::COOKIE,HeaderValue::from_str(cookie).unwrap());
        let (line_id,sb_id,pd_id):(String,String,String)=sqlx::query_as("SELECT line_id,sb_id,pd_id FROM pd_traveler_plus WHERE line_id IS NOT NULL AND sb_id IS NOT NULL AND pd_id IS NOT NULL LIMIT 1").fetch_one(&state.pool).await.unwrap();
        let f=Filter{line_id,sb_id,pd_id,start_date:"2000-01-01".into(),end_date:"2099-12-31".into()}; assert!(calculate(State(state.clone()),HeaderMap::new(),Query(f.clone())).await.is_err()); let data=calculate(State(state),headers,Query(f)).await.unwrap().0; assert!(!data.rows.is_empty());
    }
}
