//! 装置の加工区間を月単位で結合し、重複を除いて稼働時間を求める。
use super::*;
use sqlx::MySqlConnection;

#[derive(Clone, Deserialize)]
pub struct Filter { line_id:String, sb_id:String, month:String }
#[derive(sqlx::FromRow)]
struct Equipment { wp_id:String, wp_name:String, use_flag:Option<i64> }
#[derive(sqlx::FromRow)]
struct Interval { wp_id:String, start_us:Option<i64>, end_us:Option<i64> }
#[derive(Serialize,sqlx::FromRow)]
pub struct Choice { line_id:String, sb_id:String }
#[derive(Serialize)]
struct Row { wp_id:String, wp_name:String, use_flag:Option<i64>, process_us:i64, idle_us:i64, total_us:i64, incomplete_count:usize, interval_count:usize }
#[derive(Serialize)]
pub struct ResultData { rows:Vec<Row>, total_us:i64, through_date:Option<String> }

pub async fn choices(State(state):State<AppState>,headers:HeaderMap)->Result<Json<Vec<Choice>>,ApiError>{
    authorize(&state,&headers,"production-gantt",false).await?;
    Ok(Json(sqlx::query_as("SELECT DISTINCT line_id,sb_id FROM wp WHERE wp_category='Main' AND use_flag=1 AND line_id IS NOT NULL AND sb_id IS NOT NULL ORDER BY line_id,sb_id").fetch_all(&state.pool).await.map_err(db_error)?))
}

fn bounds(f:&Filter)->Result<(String,String,i64),ApiError> {
    let bad=(StatusCode::BAD_REQUEST,"ライン・工程・対象月を確認してください");
    if [&f.line_id,&f.sb_id].iter().any(|s|s.trim().is_empty()||s.len()>128) || f.month.len()!=7 { return Err(bad); }
    let first=super::op_process_time::date(&format!("{}-01",f.month)).ok_or(bad)?;
    if !(1900..=9998).contains(&first.year()) { return Err(bad); }
    let next=if first.month()==time::Month::December { time::Date::from_calendar_date(first.year()+1,time::Month::January,1) } else { time::Date::from_calendar_date(first.year(),first.month().next(),1) }.map_err(|_|bad)?;
    Ok((format!("{first} 00:00:00"),format!("{next} 00:00:00"),(next-first).whole_microseconds() as i64))
}

// 半開区間を月の範囲に切り詰め、接触・重複する区間を結合する。
fn merged_time(intervals:&mut [(i64,i64)], total:i64)->i64 {
    intervals.sort_unstable(); let mut result=0; let mut current:Option<(i64,i64)>=None;
    for &(a,b) in intervals.iter() {
        let (a,b)=(a.max(0),b.min(total)); if a>=b { continue; }
        match current { Some((start,end)) if a<=end => current=Some((start,end.max(b))),
            Some((start,end)) => {result+=end-start;current=Some((a,b));},
            None=>current=Some((a,b)) }
    }
    if let Some((start,end))=current { result+=end-start; } result
}

const DAY_US:i64=86_400_000_000;
// 当月は一覧内の実績がある最新日までを共通の分母とする。
fn report_window(first:time::Date,month_total:i64,records:&[Interval],now:time::PrimitiveDateTime)->(i64,Option<String>,Option<i64>){
    let midnight=first.midnight();
    if now.date().year()!=first.year() || now.date().month()!=first.month() {
        let last=first+time::Duration::days(month_total/DAY_US-1);
        return (month_total,Some(last.to_string()),None);
    }
    let now_us=(now-midnight).whole_microseconds() as i64;
    let mut latest:Option<i64>=None;
    for r in records {
        let candidates=match (r.start_us,r.end_us) {
            (Some(a),Some(b)) if a<b && b<=now_us => [Some(a),Some(b-1)],
            (a,b)=>[a,b],
        };
        for value in candidates.into_iter().flatten() {
            if value>=0 && value<=now_us && value<month_total {latest=Some(latest.map_or(value,|old|old.max(value)));}
        }
    }
    let Some(latest)=latest else {return (0,None,Some(now_us));};
    let days=latest/DAY_US+1;
    (days*DAY_US,Some((first+time::Duration::days(days-1)).to_string()),Some(now_us))
}

async fn query_at(conn:&mut MySqlConnection, f:&Filter,now:time::PrimitiveDateTime)->Result<ResultData,ApiError>{
    let (start,end,total)=bounds(f)?;
    let first=super::op_process_time::date(&format!("{}-01",f.month)).unwrap();
    let equipment:Vec<Equipment>=sqlx::query_as("SELECT wp_id,COALESCE(NULLIF(wp_pj_name,''),NULLIF(wp_name,''),wp_id) wp_name,CAST(use_flag AS SIGNED) use_flag FROM wp WHERE line_id=? AND sb_id=? AND wp_category='Main' AND use_flag=1 AND wp_id IS NOT NULL ORDER BY wp_id").bind(&f.line_id).bind(&f.sb_id).fetch_all(&mut *conn).await.map_err(db_error)?;
    if equipment.is_empty(){let (total_us,through_date,_)=report_window(first,total,&[],now);return Ok(ResultData{rows:Vec::new(),total_us,through_date});}
    // 月に重なる完全な加工区間と、月内に一方の時刻がある不完全な記録を取得する。
    let mut sql=QueryBuilder::<MySql>::new("SELECT wp_id,CAST(TIMESTAMPDIFF(MICROSECOND,");
    sql.push_bind(&start).push(",proc_start) AS SIGNED) start_us,CAST(TIMESTAMPDIFF(MICROSECOND,").push_bind(&start)
        .push(",proc_end) AS SIGNED) end_us FROM real_process_time WHERE line_id=").push_bind(&f.line_id)
        .push(" AND sb_id=").push_bind(&f.sb_id).push(" AND wp_id IN (");
    {let mut ids=sql.separated(",");for w in &equipment {ids.push_bind(&w.wp_id);}}
    sql.push(") AND ((proc_start<").push_bind(&end).push(" AND proc_end>").push_bind(&start)
        .push(") OR (proc_start>=").push_bind(&start).push(" AND proc_start<").push_bind(&end)
        .push(") OR (proc_end>=").push_bind(&start).push(" AND proc_end<").push_bind(&end).push(")) LIMIT 500001");
    let records:Vec<Interval>=sql.build_query_as().fetch_all(&mut *conn).await.map_err(db_error)?;
    if records.len()>500_000 {return Err((StatusCode::BAD_REQUEST,"実績が50万件を超えています。ライン・工程の範囲を確認してください"));}
    let (total,through_date,current_now)=report_window(first,total,&records,now);
    let mut groups:HashMap<String,(Vec<(i64,i64)>,usize)>=HashMap::new();
    for r in records {
        if current_now.is_some_and(|now|r.start_us.is_none_or(|a|a>now) && r.end_us.is_none_or(|b|b>now)) {continue;}
        let g=groups.entry(r.wp_id).or_default(); match (r.start_us,r.end_us) {
        (Some(a),Some(b)) if a<b && current_now.is_none_or(|now|b<=now) => g.0.push((a,b)), _=>g.1+=1
    }}
    let rows=equipment.into_iter().map(|w| {
        let (mut intervals,incomplete_count)=groups.remove(&w.wp_id).unwrap_or_default();
        let interval_count=intervals.len(); let process_us=merged_time(&mut intervals,total);
        Row{wp_id:w.wp_id,wp_name:w.wp_name,use_flag:w.use_flag,process_us,idle_us:total-process_us,total_us:total,incomplete_count,interval_count}
    }).collect();
    Ok(ResultData{rows,total_us:total,through_date})
}
async fn query(conn:&mut MySqlConnection, f:&Filter)->Result<ResultData,ApiError>{
    let local=time::OffsetDateTime::now_utc().to_offset(time::UtcOffset::from_hms(9,0,0).unwrap());
    query_at(conn,f,time::PrimitiveDateTime::new(local.date(),local.time())).await
}
pub async fn calculate(State(state):State<AppState>,headers:HeaderMap,Query(f):Query<Filter>)->Result<Json<ResultData>,ApiError>{
    authorize(&state,&headers,"production-gantt",false).await?; bounds(&f)?;
    let mut conn=state.pool.acquire().await.map_err(db_error)?; conn.close_on_drop();
    sqlx::query("SET time_zone='+09:00'").execute(&mut *conn).await.map_err(db_error)?;
    Ok(Json(query(&mut conn,&f).await?))
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn merges_overlap_and_clips_month() {
        let mut intervals=[(-10,10),(5,20),(8,12),(20,30),(40,60),(90,120),(110,130)];
        assert_eq!(merged_time(&mut intervals,100),60);
        assert_eq!(merged_time(&mut [],100),0);
    }
    #[test] fn validates_month_and_leap_year() {
        let mut f=Filter{line_id:"L".into(),sb_id:"S".into(),month:"2024-02".into()};
        assert_eq!(bounds(&f).unwrap().2,29*24*3600*1_000_000);
        f.month="2026-13".into(); assert!(bounds(&f).is_err());
        f.month="2026-2".into(); assert!(bounds(&f).is_err());
    }
    #[test] fn current_month_uses_shared_last_record_day_and_ignores_future() {
        let first=time::Date::from_calendar_date(2026,time::Month::December,1).unwrap();
        let now=first.with_hms(12,0,0).unwrap()+time::Duration::days(24);
        let month_total=31*DAY_US;
        let records=[
            Interval{wp_id:"a".into(),start_us:Some(5*DAY_US),end_us:Some(6*DAY_US)},
            Interval{wp_id:"b".into(),start_us:Some(9*DAY_US+3),end_us:Some(9*DAY_US+30)},
            Interval{wp_id:"a".into(),start_us:Some(29*DAY_US),end_us:Some(30*DAY_US)},
        ];
        let (total,through,cutoff)=report_window(first,month_total,&records,now);
        assert_eq!(total,10*DAY_US);assert_eq!(through.as_deref(),Some("2026-12-10"));assert!(cutoff.is_some());
        let (total,through,_)=report_window(first,month_total,&[],now);assert_eq!(total,0);assert!(through.is_none());
        let (total,through,cutoff)=report_window(first,month_total,&records,now+time::Duration::days(32));
        assert_eq!(total,month_total);assert_eq!(through.as_deref(),Some("2026-12-31"));assert!(cutoff.is_none());
    }
    #[tokio::test] #[ignore="開発用 MySQL の一時テーブルが必要です"]
    async fn reads_overlaps_and_incomplete_records() {
        dotenvy::dotenv().ok(); let pool=MySqlPoolOptions::new().connect(&env::var("DATABASE_URL").unwrap()).await.unwrap();
        let mut conn=pool.acquire().await.unwrap(); conn.close_on_drop();
        sqlx::query("SET time_zone='+09:00'").execute(&mut *conn).await.unwrap();
        for sql in [
            "CREATE TEMPORARY TABLE wp (line_id VARCHAR(10),sb_id VARCHAR(10),wp_id VARCHAR(10),wp_name VARCHAR(50),wp_pj_name VARCHAR(50),use_flag INT,wp_category VARCHAR(20))",
            "CREATE TEMPORARY TABLE real_process_time (line_id VARCHAR(10),sb_id VARCHAR(10),wp_id VARCHAR(10),proc_start TIMESTAMP NULL,proc_end TIMESTAMP NULL)",
            "INSERT INTO wp VALUES ('L','S','W1','Machine 1',NULL,1,'Main'),('L','S','W2','Machine 2',NULL,1,'Main'),('L','S','W3','Machine 3',NULL,1,'Sub'),('L','S','W4','Machine 4',NULL,0,'Main'),('L','S','W5','Machine 5',NULL,NULL,'Main')",
            "INSERT INTO real_process_time VALUES ('L','S','W1','2025-12-31 23:00:00','2026-01-01 02:00:00'),('L','S','W1','2026-01-01 01:00:00','2026-01-01 04:00:00'),('L','S','W1','2026-01-31 23:00:00','2026-02-01 02:00:00'),('L','S','W2','2026-01-01 12:00:00',NULL),('L','S','W3','2026-01-01 01:00:00','2026-01-01 03:00:00'),('L','S','W4','2026-01-09 01:00:00','2026-01-09 03:00:00'),('L','S','W5','2026-01-09 01:00:00','2026-01-09 03:00:00')"
        ] {sqlx::query(sql).execute(&mut *conn).await.unwrap();}
        let f=Filter{line_id:"L".into(),sb_id:"S".into(),month:"2026-01".into()};
        let data=query(&mut conn,&f).await.unwrap(); assert_eq!(data.rows.len(),2);
        assert_eq!(data.rows[0].process_us,5*3600*1_000_000); assert_eq!(data.rows[0].interval_count,3);
        assert_eq!(data.rows[0].process_us+data.rows[0].idle_us,data.total_us);
        assert_eq!(data.rows[1].process_us,0); assert_eq!(data.rows[1].incomplete_count,1);
        let now=time::Date::from_calendar_date(2026,time::Month::January,10).unwrap().with_hms(12,0,0).unwrap();
        let data=query_at(&mut conn,&f,now).await.unwrap();
        assert_eq!(data.total_us,DAY_US);assert_eq!(data.through_date.as_deref(),Some("2026-01-01"));
        assert_eq!(data.rows[0].process_us,4*3600*1_000_000);assert_eq!(data.rows[1].idle_us,DAY_US);
    }
    #[tokio::test] #[ignore="開発用 MySQL が必要です"]
    async fn reads_actual_database_with_permission() {
        dotenvy::dotenv().ok();let pool=MySqlPoolOptions::new().connect(&env::var("DATABASE_URL").unwrap()).await.unwrap();
        let state=AppState{pool,sessions:Arc::new(Mutex::new(HashMap::new()))};
        let user_id:String=sqlx::query_scalar("SELECT U.user_id FROM user U JOIN role R ON U.role_name=R.roleName JOIN role_menu RM ON RM.roleName=R.roleName JOIN menu M ON M.menu_id=RM.menu_id WHERE LOWER(TRIM(BOTH '/' FROM M.path))='production-gantt' LIMIT 1").fetch_one(&state.pool).await.unwrap();
        let response=login(State(state.clone()),HeaderMap::new(),Json(Login{user_id})).await.unwrap().into_response();
        let cookie=response.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap();
        let mut headers=HeaderMap::new();headers.insert(header::COOKIE,HeaderValue::from_str(cookie).unwrap());
        let (line_id,sb_id):(String,String)=sqlx::query_as("SELECT line_id,sb_id FROM wp WHERE wp_category='Main' AND use_flag=1 AND line_id IS NOT NULL AND sb_id IS NOT NULL LIMIT 1").fetch_one(&state.pool).await.unwrap();
        let f=Filter{line_id,sb_id,month:"2026-01".into()};
        assert!(calculate(State(state.clone()),HeaderMap::new(),Query(f.clone())).await.is_err());
        let data=calculate(State(state),headers,Query(f)).await.unwrap().0;
        assert!(!data.rows.is_empty());assert!(data.rows.iter().all(|r|r.process_us+r.idle_us==data.total_us));
    }
}
