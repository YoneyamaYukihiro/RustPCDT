//! 装置・レシピ別の処理時間中央値。
use super::*;
use rust_decimal::{Decimal, prelude::ToPrimitive};
use rust_xlsxwriter::{Workbook, Worksheet, XlsxError};
use std::collections::{BTreeMap, HashSet};

#[derive(Serialize, sqlx::FromRow)]
pub struct Choice { line_id:String, sb_id:String, op_area:Option<String>, wp_id:String, wp_name:Option<String> }
#[derive(Clone, Deserialize, Serialize)]
pub struct Filter { line_id:String, sb_id:String, wp_id:String, start_date:String, end_date:String, flow_class:String, wf_qty:Option<i32> }
#[derive(sqlx::FromRow)]
struct Raw { recipe_id:String, lot_id:Option<String>, flow_class:Option<String>, op_id:Option<String>, step_id:Option<String>, wf_qty:Option<String>, chip_qty:Option<String>, rpt:Option<String>, pit:Option<String> }
#[derive(Serialize, Deserialize)]
pub struct Row { recipe_id:String, wp_name:String, rpt_median:Option<String>, rpt_count:usize, pit_median:Option<String>, pit_count:usize }
#[derive(Deserialize)]
pub struct ExcelInput { filter:Filter, rows:Vec<Row>, selected:Vec<String>, line_name:String, sb_name:String }
fn validate(f:&Filter)->Result<(bool,bool),ApiError> {
    let bad=(StatusCode::BAD_REQUEST,"検索条件を確認してください");
    if [&f.line_id,&f.sb_id,&f.wp_id].iter().any(|s|s.trim().is_empty()||s.len()>128) || f.wf_qty.is_some_and(|x|x<1) { return Err(bad); }
    if !matches!((super::op_process_time::date(&f.start_date),super::op_process_time::date(&f.end_date)),(Some(a),Some(b)) if a<=b) { return Err(bad); }
    match f.flow_class.as_str() { "PR"=>Ok((true,false)),"ES"=>Ok((false,true)),"PR,ES"=>Ok((true,true)),_=>Err(bad) }
}
pub async fn choices(State(state):State<AppState>,headers:HeaderMap)->Result<Json<Vec<Choice>>,ApiError> {
    authorize(&state,&headers,"WpProcessTime",false).await?;
    let sql="SELECT line_id,sb_id,op_area,wp_id,wp_pj_name AS wp_name FROM wp WHERE line_id IS NOT NULL AND sb_id IS NOT NULL AND wp_category='Main' ORDER BY line_id,sb_id,op_area,wp_id";
    Ok(Json(sqlx::query_as(sql).fetch_all(&state.pool).await.map_err(db_error)?))
}
const RAW_SQL:&str="SELECT recipe_id,lot_id,flow_class,op_id,step_id,CAST(wf_proc_quantity AS CHAR) wf_qty,CAST(chip_proc_quantity AS CHAR) chip_qty,CAST(proc_time_min AS CHAR) rpt,CAST(proc_interval_time_min AS CHAR) pit FROM real_process_time WHERE line_id=? AND sb_id=? AND wp_id=? AND proc_end>=? AND proc_end<DATE_ADD(?,INTERVAL 1 DAY) AND ((?=1 AND flow_class='PR') OR (?=1 AND flow_class='ES')) AND lot_flow_type IS NULL AND auto_proc_flag=1 AND ((lot_recipe_flag=1 AND (? IS NULL OR wf_proc_quantity=?)) OR lot_recipe_flag=0) AND recipe_id IS NOT NULL ORDER BY recipe_id,proc_end LIMIT 100001";
async fn raw(state:&AppState,f:&Filter)->Result<Vec<Raw>,ApiError> {
    let (pr,es)=validate(f)?;
    let rows:Vec<Raw>=sqlx::query_as(RAW_SQL).bind(&f.line_id).bind(&f.sb_id).bind(&f.wp_id).bind(&f.start_date).bind(&f.end_date).bind(pr).bind(es).bind(f.wf_qty).bind(f.wf_qty).fetch_all(&state.pool).await.map_err(db_error)?;
    if rows.len()>100000 { return Err((StatusCode::BAD_REQUEST,"実績が10万件を超えています。期間を短くしてください")); } Ok(rows)
}
fn median(values:&mut [Decimal])->Option<Decimal> { values.sort_unstable(); let n=values.len(); if n==0 {None} else if n%2==1 {Some(values[n/2])} else {Some((values[n/2-1]+values[n/2])/Decimal::from(2))} }
fn decimal(s:&str)->Result<Decimal,ApiError> { s.parse().map_err(|_|(StatusCode::INTERNAL_SERVER_ERROR,"実績の数値を読み取れません")) }
pub async fn calculate(State(state):State<AppState>,headers:HeaderMap,Query(f):Query<Filter>)->Result<Json<Vec<Row>>,ApiError> {
    authorize(&state,&headers,"WpProcessTime",false).await?; validate(&f)?;
    let recipes:Vec<(String,Option<String>)>=sqlx::query_as("SELECT DISTINCT r.recipe_id,w.wp_pj_name FROM real_process_time r JOIN wp w ON w.line_id=r.line_id AND w.sb_id=r.sb_id AND w.wp_id=r.wp_id WHERE r.line_id=? AND r.sb_id=? AND r.wp_id=? AND r.recipe_id IS NOT NULL ORDER BY r.recipe_id").bind(&f.line_id).bind(&f.sb_id).bind(&f.wp_id).fetch_all(&state.pool).await.map_err(db_error)?;
    let mut samples:BTreeMap<String,(Vec<Decimal>,Vec<Decimal>)>=BTreeMap::new();
    for row in raw(&state,&f).await? { let v=samples.entry(row.recipe_id).or_default(); if let Some(s)=row.rpt {v.0.push(decimal(&s)?)} if let Some(s)=row.pit {v.1.push(decimal(&s)?)} }
    Ok(Json(recipes.into_iter().map(|(recipe_id,name)| { let (mut rpt,mut pit)=samples.remove(&recipe_id).unwrap_or_default(); Row{recipe_id,wp_name:name.filter(|n|!n.trim().is_empty()).unwrap_or_else(||f.wp_id.clone()),rpt_count:rpt.len(),pit_count:pit.len(),rpt_median:median(&mut rpt).map(|n|n.to_string()),pit_median:median(&mut pit).map(|n|n.to_string())} }).collect()))
}
fn xe(e:XlsxError)->ApiError {tracing::error!(%e,"Excel 出力失敗");(StatusCode::INTERNAL_SERVER_ERROR,"Excel を出力できません")}
fn number(sheet:&mut Worksheet,row:u32,col:u16,s:Option<&str>)->Result<(),ApiError>{ if let Some(s)=s { let n=s.parse::<Decimal>().map_err(|_|(StatusCode::BAD_REQUEST,"出力値を確認してください"))?; if n.normalize().mantissa().unsigned_abs().to_string().len()>15 {sheet.write_string(row,col,s).map_err(xe)?;} else {sheet.write_number(row,col,n.to_f64().ok_or((StatusCode::BAD_REQUEST,"出力値を確認してください"))?).map_err(xe)?;} } Ok(()) }
fn workbook(input:&ExcelInput,raw:&[Raw])->Result<Vec<u8>,ApiError>{
    validate(&input.filter)?; if input.rows.len()>10000||input.selected.len()>100||input.line_name.len()>256||input.sb_name.len()>256 {return Err((StatusCode::BAD_REQUEST,"出力内容を確認してください"));}
    let selected:HashSet<&str>=input.selected.iter().map(String::as_str).collect(); if selected.len()!=input.selected.len() || selected.iter().any(|s|!input.rows.iter().any(|r|r.recipe_id==*s)) {return Err((StatusCode::BAD_REQUEST,"レシピを確認してください"));}
    let mut book=Workbook::new(); let sheet=book.add_worksheet(); sheet.set_name("Summary").map_err(xe)?;
    let h=["No.","工場ライン","工程","装置ID","装置名","レシピ","処理時間Median[min]","処理時間サンプル数","処理間隔Median[min]","処理間隔サンプル数","集計開始日","集計終了日"]; for (i,v) in h.iter().enumerate(){sheet.write_string(0,i as u16,*v).map_err(xe)?;}
    for (i,r) in input.rows.iter().enumerate(){let n=(i+1) as u32; sheet.write_number(n,0,n as f64).map_err(xe)?; for(c,s) in [(1,&input.line_name),(2,&input.sb_name),(3,&input.filter.wp_id),(4,&r.wp_name),(5,&r.recipe_id),(10,&input.filter.start_date),(11,&input.filter.end_date)] {sheet.write_string(n,c,s).map_err(xe)?;} number(sheet,n,6,r.rpt_median.as_deref())?; number(sheet,n,8,r.pit_median.as_deref())?; sheet.write_number(n,7,r.rpt_count as f64).map_err(xe)?; sheet.write_number(n,9,r.pit_count as f64).map_err(xe)?; }
    for (i,recipe) in input.selected.iter().enumerate(){let sheet=book.add_worksheet(); sheet.set_name(format!("Data{}",i+1)).map_err(xe)?; let h=["工場ライン","工程","装置ID","装置名","レシピ","ロットID","種別","大工程","小工程","処理WF数","処理Chip数","処理時間[min]","処理間隔[min]"]; for(c,s) in h.iter().enumerate(){sheet.write_string(0,c as u16,*s).map_err(xe)?;}
        let name=&input.rows.iter().find(|r|r.recipe_id==*recipe).unwrap().wp_name;
        for (j,r) in raw.iter().filter(|r|r.recipe_id==*recipe).enumerate(){let n=(j+1) as u32; for(c,s) in [(0,Some(input.line_name.as_str())),(1,Some(input.sb_name.as_str())),(2,Some(input.filter.wp_id.as_str())),(3,Some(name.as_str())),(4,Some(recipe.as_str())),(5,r.lot_id.as_deref()),(6,r.flow_class.as_deref()),(7,r.op_id.as_deref()),(8,r.step_id.as_deref())] {if let Some(s)=s {sheet.write_string(n,c,s).map_err(xe)?;}} for(c,s) in [(9,r.wf_qty.as_deref()),(10,r.chip_qty.as_deref()),(11,r.rpt.as_deref()),(12,r.pit.as_deref())] {number(sheet,n,c,s)?;} }
    } book.save_to_buffer().map_err(xe)
}
pub async fn excel(State(state):State<AppState>,headers:HeaderMap,Json(input):Json<ExcelInput>)->Result<Response,ApiError>{authorize(&state,&headers,"WpProcessTime",false).await?; validate(&input.filter)?; let details=if input.selected.is_empty(){vec![]}else{raw(&state,&input.filter).await?}; let bytes=workbook(&input,&details)?; Ok(([(header::CONTENT_TYPE,"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),(header::CONTENT_DISPOSITION,"attachment; filename=WpProcessTime.xlsx")],bytes).into_response())}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn median_odd_even_and_empty(){assert_eq!(median(&mut []),None); assert_eq!(median(&mut [3.into(),1.into(),2.into()]),Some(2.into())); assert_eq!(median(&mut [4.into(),1.into()]),Some("2.5".parse().unwrap()));}
    fn sample_filter()->Filter {Filter{line_id:"L".into(),sb_id:"S".into(),wp_id:"W".into(),start_date:"2025-01-01".into(),end_date:"2025-12-31".into(),flow_class:"PR,ES".into(),wf_qty:Some(20)}}
    #[test] fn workbook_exports_summary_and_selected_detail(){use calamine::{Reader,Xlsx}; let input=ExcelInput{filter:sample_filter(),rows:vec![Row{recipe_id:"001".into(),wp_name:"装置".into(),rpt_median:Some("1.25".into()),rpt_count:1,pit_median:None,pit_count:0}],selected:vec!["001".into()],line_name:"ライン".into(),sb_name:"工程".into()}; let raw=vec![Raw{recipe_id:"001".into(),lot_id:Some("0001".into()),flow_class:Some("PR".into()),op_id:None,step_id:None,wf_qty:Some("20".into()),chip_qty:None,rpt:Some("1.25".into()),pit:None}]; let mut book:Xlsx<_>=Xlsx::new(std::io::Cursor::new(workbook(&input,&raw).unwrap())).unwrap(); assert_eq!(book.worksheet_range("Summary").unwrap().get_value((1,5)).unwrap().to_string(),"001"); assert_eq!(book.worksheet_range("Data1").unwrap().get_value((1,5)).unwrap().to_string(),"0001");}
    #[tokio::test] #[ignore="開発用 MySQL が必要です"] async fn reads_actual_database(){
        dotenvy::dotenv().ok(); let pool=MySqlPoolOptions::new().connect(&env::var("DATABASE_URL").unwrap()).await.unwrap(); let state=AppState{pool,sessions:Arc::new(Mutex::new(HashMap::new()))};
        let user_id:String=sqlx::query_scalar("SELECT U.user_id FROM user U JOIN role R ON U.role_name=R.roleName JOIN role_menu RM ON RM.roleName=R.roleName JOIN menu M ON M.menu_id=RM.menu_id WHERE LOWER(TRIM(BOTH '/' FROM M.path))='wpprocesstime' LIMIT 1").fetch_one(&state.pool).await.unwrap();
        let response=login(State(state.clone()),HeaderMap::new(),Json(Login{user_id})).await.unwrap().into_response(); let cookie=response.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap(); let mut headers=HeaderMap::new(); headers.insert(header::COOKIE,HeaderValue::from_str(cookie).unwrap());
        let options=choices(State(state.clone()),headers.clone()).await.unwrap().0; assert!(!options.is_empty()); let (line_id,sb_id,wp_id):(String,String,String)=sqlx::query_as("SELECT line_id,sb_id,wp_id FROM real_process_time WHERE line_id IS NOT NULL AND sb_id IS NOT NULL AND wp_id IS NOT NULL LIMIT 1").fetch_one(&state.pool).await.unwrap(); let f=Filter{line_id,sb_id,wp_id,start_date:"2000-01-01".into(),end_date:"2099-12-31".into(),flow_class:"PR,ES".into(),wf_qty:None}; assert!(calculate(State(state.clone()),HeaderMap::new(),Query(f.clone())).await.is_err()); let _=calculate(State(state),headers,Query(f)).await.unwrap();
    }
}
