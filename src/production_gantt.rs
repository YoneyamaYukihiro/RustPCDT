//! ロット単位の実績ガントチャート。TIMESTAMP は日本時間で読み取る。
use super::*;

#[derive(Serialize,sqlx::FromRow)]
pub struct Choice { line_id:String, sb_id:String }
#[derive(Clone,Deserialize)]
pub struct Filter { line_id:String, sb_id:String, lot_id:String }
#[derive(Clone,Deserialize)]
pub struct EquipmentFilter { line_id:String, sb_id:String, wp_id:String, start_date:String, end_date:String }
#[derive(Serialize,sqlx::FromRow)]
pub struct EquipmentChoice { line_id:String, sb_id:String, wp_id:String, wp_name:Option<String> }
#[derive(Serialize,sqlx::FromRow)]
pub struct Record { pd_id:String, lot_id:String, op_id:String, step_id:String, wp_id:String, wp_name:Option<String>, recipe_id:String, flow_class:Option<String>, work_start:Option<String>, proc_start:Option<String>, proc_end:Option<String>, work_end:Option<String>, work_wait_min:Option<String> }
fn validate(f:&Filter)->Result<(),ApiError>{
    if [&f.line_id,&f.sb_id,&f.lot_id].iter().any(|s|s.trim().is_empty()||s.len()>128){return Err((StatusCode::BAD_REQUEST,"ライン・工程・ロットを入力してください"));}
    Ok(())
}
pub async fn choices(State(state):State<AppState>,headers:HeaderMap)->Result<Json<Vec<Choice>>,ApiError>{
    authorize(&state,&headers,"production-gantt",false).await?;
    Ok(Json(sqlx::query_as("SELECT DISTINCT line_id,sb_id FROM wp WHERE line_id IS NOT NULL AND sb_id IS NOT NULL ORDER BY line_id,sb_id").fetch_all(&state.pool).await.map_err(db_error)?))
}
fn validate_equipment(f:&EquipmentFilter)->Result<(),ApiError>{
    if [&f.line_id,&f.sb_id,&f.wp_id].iter().any(|s|s.trim().is_empty()||s.len()>128){return Err((StatusCode::BAD_REQUEST,"ライン・工程・装置を選択してください"));}
    match (super::op_process_time::date(&f.start_date),super::op_process_time::date(&f.end_date)){(Some(a),Some(b)) if a<=b=>Ok(()),_=>Err((StatusCode::BAD_REQUEST,"検索期間を確認してください"))}
}
pub async fn equipment_choices(State(state):State<AppState>,headers:HeaderMap)->Result<Json<Vec<EquipmentChoice>>,ApiError>{
    authorize(&state,&headers,"production-gantt",false).await?;
    Ok(Json(sqlx::query_as("SELECT line_id,sb_id,wp_id,COALESCE(NULLIF(wp_pj_name,''),NULLIF(wp_name,''),wp_id) wp_name FROM wp WHERE line_id IS NOT NULL AND sb_id IS NOT NULL AND wp_id IS NOT NULL ORDER BY line_id,sb_id,wp_id").fetch_all(&state.pool).await.map_err(db_error)?))
}
pub async fn equipment_records(State(state):State<AppState>,headers:HeaderMap,Query(f):Query<EquipmentFilter>)->Result<Json<Vec<Record>>,ApiError>{
    authorize(&state,&headers,"production-gantt",false).await?;validate_equipment(&f)?;
    let sql="SELECT r.pd_id,r.lot_id,r.op_id,r.step_id,r.wp_id,COALESCE(NULLIF(w.wp_pj_name,''),NULLIF(w.wp_name,''),r.wp_id) wp_name,r.recipe_id,r.flow_class,CAST(r.work_start AS CHAR) work_start,CAST(r.proc_start AS CHAR) proc_start,CAST(r.proc_end AS CHAR) proc_end,CAST(r.work_end AS CHAR) work_end,CAST(r.work_wait_time_min AS CHAR) work_wait_min FROM real_process_time r LEFT JOIN wp w ON w.line_id=r.line_id AND w.sb_id=r.sb_id AND w.wp_id=r.wp_id WHERE r.line_id=? AND r.sb_id=? AND r.wp_id=? AND COALESCE(r.work_start,r.proc_start,r.proc_end,r.work_end)<DATE_ADD(?,INTERVAL 1 DAY) AND COALESCE(r.work_end,r.proc_end,r.work_start,r.proc_start)>=? ORDER BY COALESCE(r.work_start,r.proc_start,r.proc_end,r.work_end),r.lot_id,r.op_id,r.step_id,r.recipe_id LIMIT 5001";
    let mut conn=state.pool.acquire().await.map_err(db_error)?;conn.close_on_drop();
    sqlx::query("SET time_zone = '+09:00'").execute(&mut *conn).await.map_err(db_error)?;
    let rows:Vec<Record>=sqlx::query_as(sql).bind(&f.line_id).bind(&f.sb_id).bind(&f.wp_id).bind(&f.end_date).bind(&f.start_date).fetch_all(&mut *conn).await.map_err(db_error)?;
    if rows.len()>5000{return Err((StatusCode::BAD_REQUEST,"実績が5000件を超えています。期間を短くしてください"));}Ok(Json(rows))
}
pub async fn records(State(state):State<AppState>,headers:HeaderMap,Query(f):Query<Filter>)->Result<Json<Vec<Record>>,ApiError>{
    authorize(&state,&headers,"production-gantt",false).await?;validate(&f)?;
    let sql="SELECT r.pd_id,r.lot_id,r.op_id,r.step_id,r.wp_id,COALESCE(NULLIF(w.wp_pj_name,''),NULLIF(w.wp_name,''),r.wp_id) wp_name,r.recipe_id,r.flow_class,CAST(r.work_start AS CHAR) work_start,CAST(r.proc_start AS CHAR) proc_start,CAST(r.proc_end AS CHAR) proc_end,CAST(r.work_end AS CHAR) work_end,CAST(r.work_wait_time_min AS CHAR) work_wait_min FROM real_process_time r LEFT JOIN wp w ON w.line_id=r.line_id AND w.sb_id=r.sb_id AND w.wp_id=r.wp_id WHERE r.line_id=? AND r.sb_id=? AND r.lot_id=? ORDER BY COALESCE(r.work_start,r.proc_start,r.proc_end,r.work_end) IS NULL,COALESCE(r.work_start,r.proc_start,r.proc_end,r.work_end),r.op_id,r.step_id,r.wp_id,r.recipe_id";
    // TIMESTAMP の表示を日本時間に揃える。途中でキャンセルされても
    // 変更したセッション設定が他の処理に引き継がれないよう接続を破棄する。
    let mut conn=state.pool.acquire().await.map_err(db_error)?;
    conn.close_on_drop();
    sqlx::query("SET time_zone = '+09:00'").execute(&mut *conn).await.map_err(db_error)?;
    let rows:Vec<Record>=sqlx::query_as(sql).bind(&f.line_id).bind(&f.sb_id).bind(&f.lot_id).fetch_all(&mut *conn).await.map_err(db_error)?;
    Ok(Json(rows))
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn validates_filter(){let f=Filter{line_id:"L".into(),sb_id:"S".into(),lot_id:" ".into()};assert!(validate(&f).is_err());}
    #[test] fn validates_equipment_period(){let mut f=EquipmentFilter{line_id:"L".into(),sb_id:"S".into(),wp_id:"W".into(),start_date:"2026-12-22".into(),end_date:"2026-12-21".into()};assert!(validate_equipment(&f).is_err());f.end_date="2026-12-22".into();assert!(validate_equipment(&f).is_ok());f.wp_id=" ".into();assert!(validate_equipment(&f).is_err());}
    #[tokio::test] #[ignore="開発用 MySQL が必要です"] async fn reads_real_lot(){
        dotenvy::dotenv().ok();let pool=MySqlPoolOptions::new().connect(&env::var("DATABASE_URL").unwrap()).await.unwrap();let state=AppState{pool,sessions:Arc::new(Mutex::new(HashMap::new()))};
        let user_id:String=sqlx::query_scalar("SELECT U.user_id FROM user U JOIN role R ON U.role_name=R.roleName JOIN role_menu RM ON RM.roleName=R.roleName JOIN menu M ON M.menu_id=RM.menu_id WHERE LOWER(TRIM(BOTH '/' FROM M.path))='production-gantt' LIMIT 1").fetch_one(&state.pool).await.unwrap();
        let response=login(State(state.clone()),HeaderMap::new(),Json(Login{user_id})).await.unwrap().into_response();let cookie=response.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap();let mut headers=HeaderMap::new();headers.insert(header::COOKIE,HeaderValue::from_str(cookie).unwrap());
        let (line_id,sb_id,lot_id):(String,String,String)=sqlx::query_as("SELECT line_id,sb_id,lot_id FROM real_process_time WHERE line_id IS NOT NULL AND sb_id IS NOT NULL AND lot_id IS NOT NULL AND work_start IS NOT NULL AND work_start BETWEEN '2000-01-01' AND '2099-12-31' LIMIT 1").fetch_one(&state.pool).await.unwrap();
        let f=Filter{line_id,sb_id,lot_id};assert!(records(State(state.clone()),HeaderMap::new(),Query(f.clone())).await.is_err());let count:i64=sqlx::query_scalar("SELECT COUNT(*) FROM real_process_time WHERE line_id=? AND sb_id=? AND lot_id=?").bind(&f.line_id).bind(&f.sb_id).bind(&f.lot_id).fetch_one(&state.pool).await.unwrap();let rows=records(State(state.clone()),headers,Query(f)).await.unwrap().0;assert!(count>0);assert_eq!(rows.len() as i64,count);
        let types:Vec<(String,String)>=sqlx::query_as("SELECT CAST(column_name AS CHAR),CAST(data_type AS CHAR) FROM information_schema.columns WHERE table_schema=DATABASE() AND table_name='real_process_time' AND column_name IN ('work_start','proc_start','proc_end','work_end') ORDER BY column_name").fetch_all(&state.pool).await.unwrap();println!("timestamp types: {types:?}");
    }
    #[tokio::test] #[ignore="開発用 MySQL が必要です"] async fn reads_equipment_records(){
        dotenvy::dotenv().ok();let pool=MySqlPoolOptions::new().connect(&env::var("DATABASE_URL").unwrap()).await.unwrap();let state=AppState{pool,sessions:Arc::new(Mutex::new(HashMap::new()))};
        let user_id:String=sqlx::query_scalar("SELECT U.user_id FROM user U JOIN role R ON U.role_name=R.roleName JOIN role_menu RM ON RM.roleName=R.roleName JOIN menu M ON M.menu_id=RM.menu_id WHERE LOWER(TRIM(BOTH '/' FROM M.path))='production-gantt' LIMIT 1").fetch_one(&state.pool).await.unwrap();
        let response=login(State(state.clone()),HeaderMap::new(),Json(Login{user_id})).await.unwrap().into_response();let cookie=response.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap();let mut headers=HeaderMap::new();headers.insert(header::COOKIE,HeaderValue::from_str(cookie).unwrap());
        let mut conn=state.pool.acquire().await.unwrap();conn.close_on_drop();sqlx::query("SET time_zone='+09:00'").execute(&mut *conn).await.unwrap();
        let (line_id,sb_id,wp_id,date):(String,String,String,String)=sqlx::query_as("SELECT line_id,sb_id,wp_id,CAST(DATE(work_start) AS CHAR) FROM real_process_time WHERE line_id IS NOT NULL AND sb_id IS NOT NULL AND wp_id IS NOT NULL AND work_start IS NOT NULL AND work_start BETWEEN '2000-01-01' AND '2098-12-31' AND COALESCE(work_end,proc_end,work_start,proc_start)>=work_start LIMIT 1").fetch_one(&mut *conn).await.unwrap();drop(conn);
        let f=EquipmentFilter{line_id,sb_id,wp_id,start_date:date.clone(),end_date:date};assert!(equipment_records(State(state.clone()),HeaderMap::new(),Query(f.clone())).await.is_err());assert!(!equipment_choices(State(state.clone()),headers.clone()).await.unwrap().0.is_empty());assert!(!equipment_records(State(state),headers,Query(f)).await.unwrap().0.is_empty());
    }
}
