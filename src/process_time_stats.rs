//! 小工程別の実績時間の平均・中央値。
use super::*;
use rust_decimal::Decimal;
use sqlx::MySqlConnection;
use std::collections::HashMap;

const PAGE:&str="ProcessTimeStats";
const MAX_RECORDS:usize=200_000;
#[derive(Clone,Deserialize)]
pub struct Filter { line_id:String,sb_id:String,pd_id:String,start_date:String,end_date:String }
#[derive(sqlx::FromRow)]
struct Step { step_num:i64,op_id:String,step_id:String }
#[derive(sqlx::FromRow)]
struct Sample { op_id:String,step_id:String,work:Option<String>,wait:Option<String> }
#[derive(Serialize)]
pub struct ResultRow { step_num:i64,op_id:String,step_id:String,work_mean:Option<String>,work_median:Option<String>,work_count:usize,wait_mean:Option<String>,wait_median:Option<String>,wait_count:usize }
fn validate(f:&Filter)->Result<(),ApiError>{
    let bad=(StatusCode::BAD_REQUEST,"検索条件を確認してください");
    if [&f.line_id,&f.sb_id,&f.pd_id].iter().any(|s|s.trim().is_empty()||s.len()>128){return Err(bad);}
    match (super::op_process_time::date(&f.start_date),super::op_process_time::date(&f.end_date)){(Some(a),Some(b)) if a<=b=>Ok(()),_=>Err(bad)}
}
/// 値のない実績を除外し、分から時間に換算する。
fn stats(values:&mut [Decimal])->Result<(Option<String>,Option<String>,usize),ApiError>{
    let count=values.len();if count==0{return Ok((None,None,0));}
    values.sort_unstable();let mut sum=Decimal::ZERO;
    for v in values.iter(){sum=sum.checked_add(*v).ok_or((StatusCode::INTERNAL_SERVER_ERROR,"実績値が大きすぎます"))?;}
    let middle=if count%2==1{values[count/2]}else{values[count/2-1].checked_add(values[count/2]).ok_or((StatusCode::INTERNAL_SERVER_ERROR,"実績値が大きすぎます"))?/Decimal::from(2)};
    Ok((Some((sum/Decimal::from(count as u64)/Decimal::from(60)).normalize().to_string()),Some((middle/Decimal::from(60)).normalize().to_string()),count))
}
async fn query(conn:&mut MySqlConnection,f:&Filter)->Result<Vec<ResultRow>,ApiError>{
    validate(f)?;
    let steps:Vec<Step>=sqlx::query_as("SELECT CAST(step_num AS SIGNED) step_num,op_id,step_id FROM pd_traveler_plus WHERE line_id=? AND sb_id=? AND pd_id=? GROUP BY step_num,op_id,step_id ORDER BY step_num,op_id,step_id").bind(&f.line_id).bind(&f.sb_id).bind(&f.pd_id).fetch_all(&mut *conn).await.map_err(db_error)?;
    let sql="SELECT r.op_id,r.step_id,CAST(r.work_time_min AS CHAR) work,CAST(r.work_wait_time_min AS CHAR) wait FROM real_process_time r JOIN (SELECT DISTINCT op_id,step_id FROM pd_traveler_plus WHERE line_id=? AND sb_id=? AND pd_id=?) t ON t.op_id=r.op_id AND t.step_id=r.step_id WHERE r.line_id=? AND r.sb_id=? AND r.pd_id=? AND r.flow_class IN ('PR','ES') AND r.auto_proc_flag=1 AND r.work_end>=? AND r.work_end<DATE_ADD(?,INTERVAL 1 DAY) LIMIT 200001";
    let samples:Vec<Sample>=sqlx::query_as(sql).bind(&f.line_id).bind(&f.sb_id).bind(&f.pd_id).bind(&f.line_id).bind(&f.sb_id).bind(&f.pd_id).bind(&f.start_date).bind(&f.end_date).fetch_all(&mut *conn).await.map_err(db_error)?;
    if samples.len()>MAX_RECORDS{return Err((StatusCode::BAD_REQUEST,"実績が20万件を超えています。期間を短くしてください"));}
    let mut groups:HashMap<(String,String),(Vec<Decimal>,Vec<Decimal>)>=HashMap::new();
    for sample in samples {let g=groups.entry((sample.op_id,sample.step_id)).or_default();for (target,value) in [(&mut g.0,sample.work),(&mut g.1,sample.wait)] {if let Some(s)=value{target.push(s.parse::<Decimal>().map_err(|_|(StatusCode::INTERNAL_SERVER_ERROR,"実績の数値を読み取れません"))?);}}}
    let mut summaries=HashMap::new();
    for (key,(mut work,mut wait)) in groups {summaries.insert(key,(stats(&mut work)?,stats(&mut wait)?));}
    let mut result=Vec::with_capacity(steps.len());
    for step in steps {let ((work_mean,work_median,work_count),(wait_mean,wait_median,wait_count))=summaries.get(&(step.op_id.clone(),step.step_id.clone())).cloned().unwrap_or_default();result.push(ResultRow{step_num:step.step_num,op_id:step.op_id,step_id:step.step_id,work_mean,work_median,work_count,wait_mean,wait_median,wait_count});}
    Ok(result)
}
pub async fn calculate(State(state):State<AppState>,headers:HeaderMap,Query(filter):Query<Filter>)->Result<Json<Vec<ResultRow>>,ApiError>{
    authorize(&state,&headers,PAGE,false).await?;validate(&filter)?;
    // TIMESTAMP の期間判定を日本時間に揃え、中断時も設定をプールへ残さない。
    let mut conn=state.pool.acquire().await.map_err(db_error)?;conn.close_on_drop();sqlx::query("SET time_zone='+09:00'").execute(&mut *conn).await.map_err(db_error)?;
    Ok(Json(query(&mut conn,&filter).await?))
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn calculates_odd_even_and_empty_samples(){let mut none=[];assert_eq!(stats(&mut none).unwrap(),(None,None,0));let mut odd=[Decimal::from(180),Decimal::from(60),Decimal::from(120)];assert_eq!(stats(&mut odd).unwrap(),(Some("2".into()),Some("2".into()),3));let mut even=[Decimal::from(240),Decimal::from(60)];assert_eq!(stats(&mut even).unwrap(),(Some("2.5".into()),Some("2.5".into()),2));}
    #[test] fn rejects_invalid_period(){let f=Filter{line_id:"L".into(),sb_id:"S".into(),pd_id:"P".into(),start_date:"2026-02-02".into(),end_date:"2026-02-01".into()};assert!(validate(&f).is_err());}
    #[tokio::test] #[ignore="開発用 MySQL が必要です"] async fn reads_actual_database(){
        dotenvy::dotenv().ok();let pool=MySqlPoolOptions::new().connect(&env::var("DATABASE_URL").unwrap()).await.unwrap();let state=AppState{pool,sessions:Arc::new(Mutex::new(HashMap::new()))};
        let user_id:String=sqlx::query_scalar("SELECT U.user_id FROM user U JOIN role R ON U.role_name=R.roleName JOIN role_menu RM ON RM.roleName=R.roleName JOIN menu M ON M.menu_id=RM.menu_id WHERE LOWER(TRIM(BOTH '/' FROM M.path))='processtimestats' LIMIT 1").fetch_one(&state.pool).await.unwrap();
        let response=login(State(state.clone()),HeaderMap::new(),Json(Login{user_id})).await.unwrap().into_response();let cookie=response.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap();let mut headers=HeaderMap::new();headers.insert(header::COOKIE,HeaderValue::from_str(cookie).unwrap());
        let (line_id,sb_id,pd_id):(String,String,String)=sqlx::query_as("SELECT line_id,sb_id,pd_id FROM pd_traveler_plus WHERE line_id IS NOT NULL AND sb_id IS NOT NULL AND pd_id IS NOT NULL LIMIT 1").fetch_one(&state.pool).await.unwrap();
        let f=Filter{line_id,sb_id,pd_id,start_date:"2026-01-01".into(),end_date:"2026-12-31".into()};assert!(calculate(State(state.clone()),HeaderMap::new(),Query(f.clone())).await.is_err());assert!(!calculate(State(state),headers,Query(f)).await.unwrap().0.is_empty());
    }
    #[tokio::test] #[ignore="開発用 MySQL の一時テーブルが必要です"] async fn groups_samples_and_keeps_empty_steps(){
        dotenvy::dotenv().ok();let pool=MySqlPoolOptions::new().connect(&env::var("DATABASE_URL").unwrap()).await.unwrap();let mut conn=pool.acquire().await.unwrap();conn.close_on_drop();sqlx::query("SET time_zone='+09:00'").execute(&mut *conn).await.unwrap();
        for sql in ["CREATE TEMPORARY TABLE pd_traveler_plus (line_id VARCHAR(10),sb_id VARCHAR(10),pd_id VARCHAR(10),step_num INT,op_id VARCHAR(20),step_id VARCHAR(20))", "CREATE TEMPORARY TABLE real_process_time (line_id VARCHAR(10),sb_id VARCHAR(10),pd_id VARCHAR(10),op_id VARCHAR(20),step_id VARCHAR(20),flow_class VARCHAR(10),auto_proc_flag INT,work_end TIMESTAMP NULL,work_time_min DECIMAL(10,2),work_wait_time_min DECIMAL(10,2))", "INSERT INTO pd_traveler_plus VALUES ('L','S','P',1,'O','01'),('L','S','P',1,'O','01'),('L','S','P',2,'O','02')", "INSERT INTO real_process_time VALUES ('L','S','P','O','01','PR',1,'2026-01-01 00:00:00',60,120),('L','S','P','O','01','ES',1,'2026-01-01 23:59:59',180,NULL),('L','S','P','O','01','PR',1,'2026-01-02 00:00:00',999,999),('L','S','P','O','01','PR',0,'2026-01-01 10:00:00',999,999)"]{sqlx::query(sql).execute(&mut *conn).await.unwrap();}
        let f=Filter{line_id:"L".into(),sb_id:"S".into(),pd_id:"P".into(),start_date:"2026-01-01".into(),end_date:"2026-01-01".into()};let rows=query(&mut conn,&f).await.unwrap();assert_eq!(rows.len(),2);assert_eq!(rows[0].work_count,2);assert_eq!(rows[0].work_mean.as_deref(),Some("2"));assert_eq!(rows[0].work_median.as_deref(),Some("2"));assert_eq!(rows[0].wait_count,1);assert_eq!(rows[0].wait_mean.as_deref(),Some("2"));assert_eq!(rows[1].work_count,0);assert!(rows[1].work_mean.is_none());
    }
}
