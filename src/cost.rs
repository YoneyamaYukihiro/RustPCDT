//! 材料コストおよび装置メンテナンスコストの集計。
use super::*;
use rust_decimal::{Decimal, prelude::ToPrimitive};
use rust_xlsxwriter::{Workbook, Worksheet, XlsxError};
use std::collections::HashMap;

#[derive(Clone, Deserialize)]
pub struct CostFilter { page: String, line_id: Option<String>, sb_id: Option<String>, design_rule_id: Option<String>, month: Option<i32>, year: Option<i32>, category: Option<String> }
#[derive(Serialize, sqlx::FromRow)]
pub struct Choice { line_id: String, sb_id: String, design_rule_id: Option<String> }
#[derive(Serialize)]
pub struct Choices { products: Vec<Choice>, months: Vec<i64> }
#[derive(sqlx::FromRow)]
struct MaterialQuery { prts_cd: String, design_rule_id: String, material_name: Option<String>, material_pj_name: Option<String>, material_category: Option<String>, use_unit: Option<String>, natural_unit: Option<String>, material_uc: Option<Decimal>, use_value: Decimal, wf_input: Decimal }
#[derive(Clone, Serialize, Deserialize)]
pub struct MaterialRow { prts_cd: String, design_rule_id: String, material_name: String, material_category: String, material_uc: Option<String>, unit: String, price_unit:String, use_value: String, wf_input: String, material_cost: String, warning: Option<String> }
#[derive(sqlx::FromRow)]
struct WorkItem { wp_id: String, work_cycle_day: Decimal, work_cost: Decimal, recipe_accumulate: Decimal, recipe_accumulate_unit: Option<String> }
#[derive(sqlx::FromRow)]
struct Accumulate { wp_id: String, thickness: Decimal, rf_time: Decimal, wf: Decimal }
#[derive(sqlx::FromRow)]
struct WpRow { wp_id: String, wp_name: Option<String>, op_area: Option<String> }
#[derive(Serialize)]
pub struct MaintenanceRow { wp_id: String, wp_name: String, op_area: Option<String>, work_cycle_cost: String, recipe_accumulate_cost: String, total_cost: String }
fn needed(value: Option<&str>) -> Result<&str, ApiError> { value.filter(|s| !s.trim().is_empty() && s.len() <= 128).ok_or((StatusCode::BAD_REQUEST, "検索条件を選択してください")) }
fn page_name(page: &str) -> Result<&str, ApiError> { match page { "MaterialCostBudget" | "MaterialCostResult" | "WpMainteBudget" => Ok(page), _ => Err((StatusCode::BAD_REQUEST, "対象画面が正しくありません")) } }
pub async fn choices(State(state): State<AppState>, headers: HeaderMap, Query(filter): Query<CostFilter>) -> Result<Json<Choices>, ApiError> {
    let page = page_name(&filter.page)?; authorize(&state, &headers, page, false).await?;
    let products = sqlx::query_as::<_, Choice>("SELECT DISTINCT line_id,sb_id,design_rule_id FROM pd WHERE use_flag=1 AND line_id IS NOT NULL AND sb_id IS NOT NULL ORDER BY line_id,sb_id,design_rule_id").fetch_all(&state.pool).await.map_err(db_error)?;
    let months = if let (Some(line), Some(sb)) = (filter.line_id, filter.sb_id) { sqlx::query_scalar("SELECT DISTINCT CAST(month AS SIGNED) FROM wf_forecast WHERE line_id=? AND sb_id=? ORDER BY 1").bind(line).bind(sb).fetch_all(&state.pool).await.map_err(db_error)? } else { vec![] };
    Ok(Json(Choices { products, months }))
}
fn material_row(r: MaterialQuery) -> MaterialRow {
    let usage = r.use_unit.as_deref().unwrap_or(""); let natural = r.natural_unit.as_deref().unwrap_or("");
    let matches = matches!((usage,natural), ("cc/wf","L") | ("g/wf","kg") | ("Wh/wf","kWh") | ("cc/wf","cc") | ("g/wf","g") | ("m/wf","m") | ("pcs/wf","pcs"));
    let rate = if matches!(natural,"L"|"kg"|"kWh") { Decimal::from(1000) } else { Decimal::ONE };
    let cost = if matches { r.use_value * (r.material_uc.unwrap_or_default() / rate) } else { Decimal::ZERO };
    let unit = match usage { "cc/wf"=>"cc", "g/wf"=>"g", "Wh/wf"=>"Wh", "m/wf"=>"m", "pcs/wf"=>"pcs", other=>other }.to_string();
    let name = r.material_name.unwrap_or_default(); let name = if name.is_empty() { name } else if let Some(pj) = r.material_pj_name.filter(|s| !s.trim().is_empty()) { format!("{name}/{pj}") } else { name };
    let warning = if !matches { Some("材料の単位が一致しないため計算対象外です") } else if r.material_uc.is_none() { Some("単価がないため計算対象外です") } else { None };
    MaterialRow { prts_cd:r.prts_cd, design_rule_id:r.design_rule_id, material_name:name, material_category:r.material_category.unwrap_or_default(), material_uc:r.material_uc.map(|v|v.to_string()), unit, price_unit:natural.to_string(), use_value:r.use_value.to_string(), wf_input:r.wf_input.to_string(), material_cost:cost.to_string(), warning:warning.map(str::to_string) }
}
fn combine_material_rows(rows: Vec<MaterialQuery>) -> Vec<MaterialRow> {
    let mut grouped: Vec<MaterialQuery> = Vec::new();
    let mut indexes = HashMap::new();
    for row in rows {
        if let Some(&index) = indexes.get(&row.prts_cd) {
            let existing: &mut MaterialQuery = &mut grouped[index];
            existing.use_value += row.use_value;
            existing.wf_input += row.wf_input;
        } else {
            indexes.insert(row.prts_cd.clone(), grouped.len());
            grouped.push(row);
        }
    }
    grouped.into_iter().map(material_row).collect()
}
pub async fn material(State(state): State<AppState>, headers: HeaderMap, Query(filter): Query<CostFilter>) -> Result<Json<Vec<MaterialRow>>, ApiError> {
    let page = page_name(&filter.page)?; if page == "WpMainteBudget" { return Err((StatusCode::BAD_REQUEST, "対象画面が正しくありません")); } authorize(&state, &headers, page, false).await?;
    let (line,sb)=(needed(filter.line_id.as_deref())?,needed(filter.sb_id.as_deref())?);
    let design=match filter.design_rule_id.as_deref(){None=>None,Some(s) if s.trim().is_empty()=>None,Some(s) if s.len()<=128=>Some(s),_=>return Err((StatusCode::BAD_REQUEST,"検索条件を選択してください"))};
    let design_name=design.unwrap_or("ALL");
    let month=filter.month.filter(|v|(1..=12).contains(v)).ok_or((StatusCode::BAD_REQUEST,"月を選択してください"))?;
    let common = " LEFT JOIN convert_gas_unit GAS ON GAS.prts_cd=D.prts_cd LEFT JOIN convert_liquid_unit LIQ ON LIQ.prts_cd=D.prts_cd LEFT JOIN convert_target_unit TGT ON TGT.prts_cd=D.prts_cd LEFT JOIN convert_object_unit OBJ ON OBJ.prts_cd=D.prts_cd";
    let select = "SELECT C.prts_cd, ? AS design_rule_id, D.material_name,D.material_pj_name,D.material_category,D.mu_unit AS use_unit,COALESCE(GAS.use_unit,LIQ.use_unit,TGT.use_unit,OBJ.use_unit) AS natural_unit,P.uc AS material_uc,";
    let rows = if page == "MaterialCostBudget" {
        let design_clause=if design.is_some() { " AND A.design_rule_id=?" } else { "" };
        let sql = format!("{select} CAST(IFNULL(E.wf_input,0) AS DECIMAL(30,6)) AS wf_input,AVG(C.value)*IFNULL(E.wf_input,0) AS use_value FROM pd A JOIN pd_traveler_plus B ON B.line_id=A.line_id AND B.sb_id=A.sb_id AND B.pd_id=A.pd_id JOIN recipe_material_usage C ON C.wp_id=B.wp_id AND C.recipe_id=B.recipe_id JOIN material D ON D.prts_cd=C.prts_cd LEFT JOIN wf_forecast E ON E.sb_id=A.sb_id AND E.line_id=A.line_id AND E.pd_id=A.pd_id AND E.month=? LEFT JOIN payment_uc_plus P ON P.prts_cd=D.prts_cd AND P.invalid_date IS NULL AND P.seq=(SELECT MAX(P2.seq) FROM payment_uc_plus P2 WHERE P2.prts_cd=D.prts_cd AND P2.invalid_date IS NULL) {common} WHERE A.use_flag=1 AND A.line_id=? AND A.sb_id=?{design_clause} AND C.prts_cd IS NOT NULL AND C.value>0 GROUP BY C.prts_cd,A.design_rule_id,A.pd_id,B.op_id,B.step_id,D.material_name,D.material_pj_name,D.payment_category,D.material_category,D.mu_unit,P.uc,E.wf_input,GAS.use_unit,LIQ.use_unit,TGT.use_unit,OBJ.use_unit ORDER BY D.material_category,D.payment_category,C.prts_cd");
        let mut query=sqlx::query_as::<_,MaterialQuery>(&sql).bind(design_name).bind(month).bind(line).bind(sb);
        if let Some(value)=design {query=query.bind(value);}
        query.fetch_all(&state.pool).await.map_err(db_error)?
    } else {
        let year=filter.year.filter(|y|(1900..=9999).contains(y)).ok_or((StatusCode::BAD_REQUEST,"年を指定してください"))?;
        let design_clause=if design.is_some() { " AND design_rule_id=?" } else { "" };
        let sql = format!("{select} CAST(A.wf_count AS DECIMAL(30,6)) AS wf_input,C.value*A.wf_count AS use_value FROM (SELECT wp_id,recipe_id,SUM(wf_count) AS wf_count FROM result_recipe WHERE line_id=? AND sb_id=? AND year=? AND month=?{design_clause} GROUP BY wp_id,recipe_id) A JOIN recipe_material_usage C ON A.wp_id=C.wp_id AND A.recipe_id=C.recipe_id JOIN material D ON D.prts_cd=C.prts_cd LEFT JOIN payment_uc_plus P ON P.prts_cd=D.prts_cd AND P.invalid_date IS NULL AND P.seq=(SELECT MAX(P2.seq) FROM payment_uc_plus P2 WHERE P2.prts_cd=D.prts_cd AND P2.invalid_date IS NULL) {common} WHERE C.value>0 ORDER BY D.material_category,D.payment_category,C.prts_cd");
        let mut query=sqlx::query_as::<_,MaterialQuery>(&sql).bind(design_name).bind(line).bind(sb).bind(year).bind(month);
        if let Some(value)=design {query=query.bind(value);}
        query.fetch_all(&state.pool).await.map_err(db_error)?
    };
    Ok(Json(combine_material_rows(rows)))
}
#[derive(Deserialize)]
pub struct MaterialExcel { filter:CostFilter, rows:Vec<MaterialRow>, line_name:String, sb_name:String }
fn excel_error(error:XlsxError)->ApiError {tracing::error!(%error,"Excel 出力失敗");(StatusCode::INTERNAL_SERVER_ERROR,"Excel を出力できません")}
fn write_decimal(sheet:&mut Worksheet,row:u32,col:u16,value:&str)->Result<(),ApiError>{
    let number=value.parse::<Decimal>().map_err(|_|(StatusCode::BAD_REQUEST,"出力する数値が正しくありません"))?;
    if number.normalize().mantissa().unsigned_abs().to_string().len()>15 {sheet.write_string(row,col,value).map_err(excel_error)?;}
    else {sheet.write_number(row,col,number.to_f64().ok_or((StatusCode::BAD_REQUEST,"出力する数値が正しくありません"))?).map_err(excel_error)?;}
    Ok(())
}
fn material_workbook(input:&MaterialExcel)->Result<Vec<u8>,ApiError>{
    let f=&input.filter;
    if f.page!="MaterialCostResult" || input.rows.len()>10_000 || input.line_name.len()>256 || input.sb_name.len()>256 {return Err((StatusCode::BAD_REQUEST,"出力内容を確認してください"));}
    needed(f.line_id.as_deref())?;needed(f.sb_id.as_deref())?;
    let year=f.year.filter(|v|(1900..=9999).contains(v)).ok_or((StatusCode::BAD_REQUEST,"年を指定してください"))?;
    let month=f.month.filter(|v|(1..=12).contains(v)).ok_or((StatusCode::BAD_REQUEST,"月を選択してください"))?;
    let design=f.design_rule_id.as_deref().filter(|s|!s.trim().is_empty()).unwrap_or("ALL");
    if design.len()>128{return Err((StatusCode::BAD_REQUEST,"検索条件を確認してください"));}
    let date=format!("{year}/{month:02}");
    let mut book=Workbook::new();let sheet=book.add_worksheet();sheet.set_name("Sheet1").map_err(excel_error)?;
    let headers=["No.","工場ライン","工程","集計年月","設計ルール","部品コード","カテゴリ","材料名","単価[円]","単価単位","使用量","使用量単位","処理WF数","材料Cost[円]","注意"];
    for (c,title) in headers.iter().enumerate(){sheet.write_string(0,c as u16,*title).map_err(excel_error)?;}
    for (i,r) in input.rows.iter().enumerate(){
        let n=(i+1) as u32;sheet.write_number(n,0,n as f64).map_err(excel_error)?;
        for (c,value) in [(1,input.line_name.as_str()),(2,input.sb_name.as_str()),(3,date.as_str()),(4,design),(5,r.prts_cd.as_str()),(6,r.material_category.as_str()),(7,r.material_name.as_str()),(9,r.price_unit.as_str()),(11,r.unit.as_str()),(14,r.warning.as_deref().unwrap_or(""))] {
            if value.len()>32767{return Err((StatusCode::BAD_REQUEST,"出力内容が長すぎます"));}
            sheet.write_string(n,c,value).map_err(excel_error)?;
        }
        if let Some(value)=&r.material_uc{write_decimal(sheet,n,8,value)?;}
        for (c,value) in [(10,&r.use_value),(12,&r.wf_input),(13,&r.material_cost)]{write_decimal(sheet,n,c,value)?;}
    }
    book.save_to_buffer().map_err(excel_error)
}
pub async fn material_excel(State(state):State<AppState>,headers:HeaderMap,Json(input):Json<MaterialExcel>)->Result<Response,ApiError>{
    authorize(&state,&headers,"MaterialCostResult",false).await?;
    Ok(([(header::CONTENT_TYPE,"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),(header::CONTENT_DISPOSITION,"attachment; filename=cost_material_result.xlsx")],material_workbook(&input)?).into_response())
}
pub async fn maintenance(State(state): State<AppState>, headers: HeaderMap, Query(filter): Query<CostFilter>) -> Result<Json<Vec<MaintenanceRow>>, ApiError> {
    if filter.page != "WpMainteBudget" { return Err((StatusCode::BAD_REQUEST,"対象画面が正しくありません")); } authorize(&state,&headers,"WpMainteBudget",false).await?;
    let (line,sb,category)=(needed(filter.line_id.as_deref())?,needed(filter.sb_id.as_deref())?,needed(filter.category.as_deref())?);
    let month=filter.month.filter(|v|(1..=12).contains(v)).ok_or((StatusCode::BAD_REQUEST,"月を選択してください"))?;
    let acc_sql="SELECT AAA.wp_id, SUM(AAA.thickness_total) AS thickness, SUM(AAA.rf_time_total) AS rf_time, SUM(AAA.wf_total) AS wf FROM (SELECT BB.wp_id, IFNULL(AA.wf_input*(CC.thickness/AA.step_count),0) AS thickness_total, IFNULL(AA.wf_input*(CC.rf_time/AA.step_count),0) AS rf_time_total, AA.wf_input*(1.0/AA.step_count) AS wf_total FROM (SELECT B.line_id,B.sb_id,B.pd_id,B.step_num,MAX(A.wf_input) AS wf_input,COUNT(B.step_num) AS step_count FROM wf_forecast A JOIN pd_traveler_plus B ON B.line_id=A.line_id AND B.sb_id=A.sb_id AND B.pd_id=A.pd_id JOIN (SELECT DISTINCT wp_id FROM wp_routine_maintenance WHERE recipe_accumulate>0 AND recipe_accumulate_unit IS NOT NULL AND work_cost>0) C ON C.wp_id=B.wp_id JOIN wp D ON D.line_id=B.line_id AND D.sb_id=B.sb_id AND D.wp_id=B.wp_id WHERE A.line_id=? AND A.sb_id=? AND A.month=? AND A.wf_input>0 AND D.wp_category=? GROUP BY B.line_id,B.sb_id,B.pd_id,B.step_num) AA JOIN pd_traveler_plus BB ON BB.line_id=AA.line_id AND BB.sb_id=AA.sb_id AND BB.pd_id=AA.pd_id AND BB.step_num=AA.step_num JOIN recipe CC ON CC.line_id=BB.line_id AND CC.sb_id=BB.sb_id AND CC.wp_id=BB.wp_id AND CC.recipe_id=BB.recipe_id) AAA GROUP BY AAA.wp_id";
    let accum:HashMap<String,Accumulate>=sqlx::query_as::<_,Accumulate>(acc_sql).bind(line).bind(sb).bind(month).bind(category).fetch_all(&state.pool).await.map_err(db_error)?.into_iter().map(|a|(a.wp_id.clone(),a)).collect();
    let items=sqlx::query_as::<_,WorkItem>("SELECT A.wp_id,CAST(IFNULL(B.work_cycle_day,0) AS DECIMAL(30,6)) AS work_cycle_day,CAST(B.work_cost AS DECIMAL(30,6)) AS work_cost,CAST(IFNULL(B.recipe_accumulate,0) AS DECIMAL(30,6)) AS recipe_accumulate,B.recipe_accumulate_unit FROM wp A JOIN wp_routine_maintenance B ON B.wp_id=A.wp_id WHERE A.line_id=? AND A.sb_id=? AND ((B.work_cycle_day>0 AND B.work_cost>0) OR (B.recipe_accumulate>0 AND B.recipe_accumulate_unit IS NOT NULL AND B.work_cost>0))").bind(line).bind(sb).fetch_all(&state.pool).await.map_err(db_error)?;
    let mut costs:HashMap<String,(Decimal,Decimal)>=HashMap::new();
    for item in items { let total=costs.entry(item.wp_id.clone()).or_default(); if item.work_cycle_day>Decimal::ZERO { total.0+=item.work_cost/item.work_cycle_day*Decimal::from(30); } else if item.recipe_accumulate>Decimal::ZERO { if let Some(a)=accum.get(&item.wp_id) { let v=match item.recipe_accumulate_unit.as_deref(){Some("膜厚(um)")=>a.thickness,Some("kWh数(kWh)")=>a.rf_time,Some("Wafer数(wf)")=>a.wf,_=>Decimal::ZERO}; total.1+=item.work_cost/item.recipe_accumulate*v; } } }
    let wps=sqlx::query_as::<_,WpRow>("SELECT wp_id,wp_pj_name AS wp_name,op_area FROM wp WHERE line_id=? AND sb_id=? AND wp_category=? AND use_flag=1 ORDER BY wp_id").bind(line).bind(sb).bind(category).fetch_all(&state.pool).await.map_err(db_error)?;
    Ok(Json(wps.into_iter().map(|w| { let (cycle,acc)=costs.get(&w.wp_id).copied().unwrap_or_default(); MaintenanceRow { wp_name:w.wp_name.unwrap_or_else(||w.wp_id.clone()),wp_id:w.wp_id,op_area:w.op_area,work_cycle_cost:cycle.to_string(),recipe_accumulate_cost:acc.to_string(),total_cost:(cycle+acc).to_string() } }).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn excel_fixture()->MaterialExcel {
        MaterialExcel{filter:CostFilter{page:"MaterialCostResult".into(),line_id:Some("L".into()),sb_id:Some("S".into()),design_rule_id:None,month:Some(4),year:Some(2026),category:None},line_name:"ライン".into(),sb_name:"工程".into(),rows:vec![MaterialRow{prts_cd:"00123".into(),design_rule_id:"ALL".into(),material_name:"材料".into(),material_category:"薬品".into(),material_uc:Some("1234567890123456".into()),unit:"cc".into(),price_unit:"L".into(),use_value:"12.5".into(),wf_input:"3".into(),material_cost:"25".into(),warning:Some("注意".into())}]}
    }
    #[test]
    fn material_excel_preserves_codes_precision_and_conditions() {
        use calamine::{Reader,Xlsx,Data};
        let input=excel_fixture();let bytes=material_workbook(&input).unwrap();
        let mut book:Xlsx<_>=Xlsx::new(std::io::Cursor::new(bytes)).unwrap();let sheet=book.worksheet_range("Sheet1").unwrap();
        assert_eq!(sheet.get_value((0,3)).unwrap().to_string(),"集計年月");
        assert_eq!(sheet.get_value((1,3)).unwrap().to_string(),"2026/04");
        assert_eq!(sheet.get_value((1,4)).unwrap().to_string(),"ALL");
        assert_eq!(sheet.get_value((1,5)),Some(&Data::String("00123".into())));
        assert_eq!(sheet.get_value((1,8)),Some(&Data::String("1234567890123456".into())));
        assert_eq!(sheet.get_value((1,10)),Some(&Data::Float(12.5)));
        assert_eq!(sheet.get_value((1,14)).unwrap().to_string(),"注意");
        let mut bad=excel_fixture();bad.rows[0].use_value="invalid".into();assert!(material_workbook(&bad).is_err());
        bad=excel_fixture();bad.filter.page="MaterialCostBudget".into();assert!(material_workbook(&bad).is_err());
    }
    #[tokio::test]
    async fn material_excel_requires_session(){
        let pool=MySqlPoolOptions::new().connect_lazy("mysql://test:test@127.0.0.1/test").unwrap();
        let state=AppState{pool,sessions:Arc::new(Mutex::new(HashMap::new()))};
        let result=material_excel(State(state),HeaderMap::new(),Json(excel_fixture())).await;
        assert!(matches!(result,Err((StatusCode::UNAUTHORIZED,_))));
    }
    #[test]
    fn material_cost_converts_units_and_preserves_unknowns() {
        let make = |usage: &str, natural: &str| MaterialQuery { prts_cd:"x".into(), design_rule_id:"d".into(), material_name:Some("材料".into()), material_pj_name:None, material_category:None, use_unit:Some(usage.into()), natural_unit:Some(natural.into()), material_uc:Some(Decimal::from(2000)), use_value:Decimal::from(3), wf_input:Decimal::ONE };
        assert_eq!(material_row(make("cc/wf","L")).material_cost, "6");
        assert_eq!(material_row(make("cc/wf","kg")).material_cost, "0");
        assert!(material_row(make("cc/wf","kg")).warning.is_some());
    }
    #[test]
    fn material_rows_are_summed_per_part() {
        let make = |value, wf| MaterialQuery { prts_cd:"001".into(), design_rule_id:"d".into(), material_name:Some("材料".into()), material_pj_name:None, material_category:None, use_unit:Some("cc/wf".into()), natural_unit:Some("L".into()), material_uc:Some(Decimal::from(2000)), use_value:Decimal::from(value), wf_input:Decimal::from(wf) };
        let rows = combine_material_rows(vec![make(10, 5), make(20, 10)]);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].use_value, "30");
        assert_eq!(rows[0].wf_input, "15");
        assert_eq!(rows[0].material_cost, "60");
    }
    #[tokio::test]
    #[ignore = "開発用 MySQL が必要です"]
    async fn cost_queries_against_development_db() {
        dotenvy::dotenv().ok(); let pool=MySqlPoolOptions::new().connect(&env::var("DATABASE_URL").unwrap()).await.unwrap();
        let state=AppState { pool,sessions:Arc::new(Mutex::new(HashMap::new())) };
        for page in ["MaterialCostBudget","MaterialCostResult","WpMainteBudget"] {
            let user_id:String=sqlx::query_scalar("SELECT U.user_id FROM user U JOIN role R ON U.role_name=R.roleName JOIN role_menu RM ON RM.roleName=R.roleName JOIN menu M ON M.menu_id=RM.menu_id WHERE LOWER(TRIM(BOTH '/' FROM M.path))=LOWER(?) LIMIT 1").bind(page).fetch_one(&state.pool).await.unwrap();
            let response=login(State(state.clone()),HeaderMap::new(),Json(Login{user_id})).await.unwrap().into_response();
            let cookie=response.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap(); let mut headers=HeaderMap::new(); headers.insert(header::COOKIE,HeaderValue::from_str(cookie).unwrap());
            let products=choices(State(state.clone()),headers.clone(),Query(CostFilter{page:page.into(),line_id:None,sb_id:None,design_rule_id:None,month:None,year:None,category:None})).await.unwrap().0.products;
            let c=products.iter().find(|c|c.design_rule_id.is_some()).unwrap();
            let _ = choices(State(state.clone()),headers.clone(),Query(CostFilter{page:page.into(),line_id:Some(c.line_id.clone()),sb_id:Some(c.sb_id.clone()),design_rule_id:None,month:None,year:None,category:None})).await.unwrap();
            let mut f=CostFilter{page:page.into(),line_id:Some(c.line_id.clone()),sb_id:Some(c.sb_id.clone()),design_rule_id:c.design_rule_id.clone(),month:Some(4),year:Some(2026),category:Some("Main".into())};
            if page=="MaterialCostResult" {
                let sample:Option<(String,String,String,i64,i64)>=sqlx::query_as("SELECT R.line_id,R.sb_id,R.design_rule_id,CAST(R.year AS SIGNED),CAST(R.month AS SIGNED) FROM result_recipe R JOIN recipe_material_usage M ON M.wp_id=R.wp_id AND M.recipe_id=R.recipe_id WHERE M.value>0 AND R.design_rule_id IS NOT NULL AND R.year BETWEEN 1900 AND 9999 AND R.month BETWEEN 1 AND 12 LIMIT 1").fetch_optional(&state.pool).await.unwrap();
                if let Some((line,sb,design,year,month))=sample { f.line_id=Some(line); f.sb_id=Some(sb); f.design_rule_id=Some(design); f.year=Some(year as i32); f.month=Some(month as i32); }
            }
            if page=="WpMainteBudget" { let rows=maintenance(State(state.clone()),headers,Query(f)).await.unwrap().0; println!("{page}: {} 件", rows.len()); } else {
                let selected=material(State(state.clone()),headers.clone(),Query(f.clone())).await.unwrap().0;
                let mut all_filter=f.clone();all_filter.design_rule_id=None;
                let all=material(State(state.clone()),headers.clone(),Query(all_filter.clone())).await.unwrap().0;
                for row in &selected {
                    let combined=all.iter().find(|r|r.prts_cd==row.prts_cd).expect("ALL に選択時の材料が含まれる");
                    assert_eq!(combined.design_rule_id,"ALL");
                    assert!(combined.use_value.parse::<Decimal>().unwrap()>=row.use_value.parse::<Decimal>().unwrap());
                }
                if page=="MaterialCostResult" && !selected.is_empty(){
                    let input=MaterialExcel{filter:f.clone(),rows:selected.clone(),line_name:f.line_id.clone().unwrap(),sb_name:f.sb_id.clone().unwrap()};
                    let response=material_excel(State(state.clone()),headers.clone(),Json(input)).await.unwrap();
                    assert_eq!(response.status(),StatusCode::OK);
                    let bytes=axum::body::to_bytes(response.into_body(),10*1024*1024).await.unwrap();
                    use calamine::{Reader,Xlsx};
                    let mut book:Xlsx<_>=Xlsx::new(std::io::Cursor::new(bytes)).unwrap();
                    assert_eq!(book.worksheet_range("Sheet1").unwrap().height(),selected.len()+1);
                }
                all_filter.design_rule_id=Some(String::new());
                let empty=material(State(state.clone()),headers,Query(all_filter)).await.unwrap().0;
                assert_eq!(all.len(),empty.len());
                println!("{page}: 選択 {} 件、すべて {} 件", selected.len(),all.len());
            }
        }
    }
}
