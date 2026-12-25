//! ラインごとの用力基本設定。
use super::*;
use rust_decimal::Decimal;
use sqlx::{pool::PoolConnection, MySqlConnection};

const PAGE:&str="PowerUsage";
const SELECT_ROW:&str="SELECT CAST(pu_num AS SIGNED) pu_num,line_id,pu_name,pu_unit,prts_cd,CAST(uc AS CHAR) uc,uc_unit,remark,remark_2,CAST(update_time AS CHAR) update_time,update_usr_id FROM power_usage_unit";
#[derive(Debug,Clone,Serialize,Deserialize,PartialEq,sqlx::FromRow)]
pub struct PowerRow { pu_num:i64,line_id:String,pu_name:String,pu_unit:String,prts_cd:Option<String>,uc:Option<String>,uc_unit:String,remark:Option<String>,remark_2:Option<String>,update_time:Option<String>,update_usr_id:Option<String> }
#[derive(Serialize,sqlx::FromRow)]
pub struct PowerDisplayRow { #[serde(flatten)] #[sqlx(flatten)] row:PowerRow, update_user_name:Option<String> }
#[derive(Deserialize)]
pub struct Filter { line_id:String }
#[derive(Deserialize)]
pub struct Values { pu_name:String,pu_unit:String,prts_cd:Option<String>,uc:Option<String>,uc_unit:String,remark:Option<String>,remark_2:Option<String> }
#[derive(Deserialize)]
pub struct Edit { original:PowerRow,edited:Values }

fn valid_text(value:&str,max:usize)->bool { value.chars().count()<=max && !value.contains('\0') }
fn validate_edit(edit:&Edit)->Result<Option<Decimal>,ApiError>{
    let bad=(StatusCode::BAD_REQUEST,"入力内容を確認してください");
    let row=&edit.original;let v=&edit.edited;
    if row.pu_num<=0 || row.pu_num>i32::MAX as i64 || row.line_id.trim().is_empty() || !valid_text(&row.line_id,2) || v.pu_name.trim().is_empty() || !valid_text(&v.pu_name,30) || !valid_text(&v.pu_unit,8) || !valid_text(&v.uc_unit,8) || v.prts_cd.as_deref().is_some_and(|x|!valid_text(x,18)) || v.remark.as_deref().is_some_and(|x|!valid_text(x,200)) || v.remark_2.as_deref().is_some_and(|x|!valid_text(x,200)) {return Err(bad);}
    match v.uc.as_deref(){None=>Ok(None),Some(s)=>{let n=s.parse::<Decimal>().map_err(|_|(StatusCode::BAD_REQUEST,"単価は小数点以下5桁、整数11桁以内の0以上の数値で入力してください"))?;let n=n.normalize();if n.is_sign_negative()||n.scale()>5||n>=Decimal::from(100_000_000_000u64){return Err((StatusCode::BAD_REQUEST,"単価は小数点以下5桁、整数11桁以内の0以上の数値で入力してください"));}Ok(Some(n))}}
}
async fn local_connection(pool:&MySqlPool)->Result<PoolConnection<MySql>,ApiError>{
    // TIMESTAMP の表示を日本時間に揃える。中断時も設定を他の要求に引き継がない。
    let mut conn=pool.acquire().await.map_err(db_error)?;conn.close_on_drop();sqlx::query("SET time_zone='+09:00'").execute(&mut *conn).await.map_err(db_error)?;Ok(conn)
}
pub async fn choices(State(state):State<AppState>,headers:HeaderMap)->Result<Json<Vec<String>>,ApiError>{
    authorize(&state,&headers,PAGE,false).await?;
    Ok(Json(sqlx::query_scalar("SELECT DISTINCT line_id FROM power_usage_unit WHERE line_id IS NOT NULL AND line_id<>'' ORDER BY line_id").fetch_all(&state.pool).await.map_err(db_error)?))
}
async fn read_display_rows(conn:&mut MySqlConnection,line:&str)->Result<Vec<PowerDisplayRow>,ApiError>{
    let sql="SELECT CAST(p.pu_num AS SIGNED) pu_num,p.line_id,p.pu_name,p.pu_unit,p.prts_cd,CAST(p.uc AS CHAR) uc,p.uc_unit,p.remark,p.remark_2,CAST(p.update_time AS CHAR) update_time,p.update_usr_id,COALESCE(NULLIF(TRIM(u.user_name),''),NULLIF(p.update_usr_id,'')) AS update_user_name FROM power_usage_unit p LEFT JOIN user u ON u.user_id=p.update_usr_id WHERE p.line_id=? ORDER BY p.pu_num";
    sqlx::query_as(sql).bind(line).fetch_all(conn).await.map_err(db_error)
}
pub async fn list(State(state):State<AppState>,headers:HeaderMap,Query(filter):Query<Filter>)->Result<Json<Vec<PowerDisplayRow>>,ApiError>{
    authorize(&state,&headers,PAGE,false).await?;
    if filter.line_id.trim().is_empty()||!valid_text(&filter.line_id,2){return Err((StatusCode::BAD_REQUEST,"ラインを選択してください"));}
    let mut conn=local_connection(&state.pool).await?;
    Ok(Json(read_display_rows(&mut conn,&filter.line_id).await?))
}
async fn update_locked(conn:&mut MySqlConnection,edit:&Edit,user:&str)->Result<(),ApiError>{
    let price=validate_edit(edit)?;let original=&edit.original;
    let sql=format!("{SELECT_ROW} WHERE pu_num=? AND line_id=? FOR UPDATE");
    let current:Option<PowerRow>=sqlx::query_as(&sql).bind(original.pu_num).bind(&original.line_id).fetch_optional(&mut *conn).await.map_err(db_error)?;
    if current.as_ref()!=Some(original){return Err((StatusCode::CONFLICT,"用力設定が他で更新されました。再検索してください"));}
    let v=&edit.edited;
    sqlx::query("UPDATE power_usage_unit SET pu_name=?,pu_unit=?,prts_cd=?,uc=?,uc_unit=?,remark=?,remark_2=?,update_time=CURRENT_TIMESTAMP,update_usr_id=? WHERE pu_num=? AND line_id=?")
        .bind(&v.pu_name).bind(&v.pu_unit).bind(&v.prts_cd).bind(price).bind(&v.uc_unit).bind(&v.remark).bind(&v.remark_2).bind(user).bind(original.pu_num).bind(&original.line_id).execute(&mut *conn).await.map_err(db_error)?;
    Ok(())
}
pub async fn update(State(state):State<AppState>,headers:HeaderMap,Json(edit):Json<Edit>)->Result<StatusCode,ApiError>{
    let user=authorize(&state,&headers,PAGE,true).await?.user.user_id;
    validate_edit(&edit)?;
    let mut conn=local_connection(&state.pool).await?;
    let mut tx=sqlx::Connection::begin(&mut *conn).await.map_err(db_error)?;
    update_locked(&mut tx,&edit,&user).await?;
    tx.commit().await.map_err(db_error)?;Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample()->Edit {Edit{original:PowerRow{pu_num:1,line_id:"H1".into(),pu_name:"電力".into(),pu_unit:"kW".into(),prts_cd:Some("0001".into()),uc:Some("12.34000".into()),uc_unit:"kWh".into(),remark:None,remark_2:None,update_time:None,update_usr_id:None},edited:Values{pu_name:"電力".into(),pu_unit:"kW".into(),prts_cd:Some("0001".into()),uc:Some("12.34".into()),uc_unit:"kWh".into(),remark:None,remark_2:None}}}
    #[test] fn input_validation_preserves_code_and_checks_price(){let mut e=sample();assert_eq!(validate_edit(&e).unwrap(),Some("12.34".parse().unwrap()));assert_eq!(e.edited.prts_cd.as_deref(),Some("0001"));e.edited.uc=Some("99999999999.99999".into());assert!(validate_edit(&e).is_ok());for value in ["100000000000","0.000001","-1","abc"]{e.edited.uc=Some(value.into());assert!(validate_edit(&e).is_err(),"{value}");}e.edited.uc=None;assert!(validate_edit(&e).is_ok());e.edited.pu_name=" ".into();assert!(validate_edit(&e).is_err());}
    #[tokio::test]
    #[ignore = "開発用 MySQL の一時テーブルが必要です"]
    async fn update_uses_snapshot_and_rolls_back() {
        dotenvy::dotenv().ok();let pool=MySqlPoolOptions::new().connect(&env::var("DATABASE_URL").unwrap()).await.unwrap();let mut conn=local_connection(&pool).await.unwrap();
        sqlx::query("CREATE TEMPORARY TABLE user (user_id VARCHAR(20) PRIMARY KEY,user_name VARCHAR(128))").execute(&mut *conn).await.unwrap();
        sqlx::query("CREATE TEMPORARY TABLE power_usage_unit (pu_num INT PRIMARY KEY,line_id VARCHAR(2) NOT NULL,pu_name VARCHAR(30) NOT NULL,pu_unit VARCHAR(8) NOT NULL,prts_cd VARCHAR(18),uc DECIMAL(16,5),uc_unit VARCHAR(8) NOT NULL,remark VARCHAR(200),remark_2 VARCHAR(200),update_time TIMESTAMP NULL,update_usr_id VARCHAR(20)) ENGINE=InnoDB").execute(&mut *conn).await.unwrap();
        sqlx::query("INSERT INTO user VALUES ('known','名前'),('blank','')").execute(&mut *conn).await.unwrap();
        sqlx::query("INSERT INTO power_usage_unit (pu_num,line_id,pu_name,pu_unit,prts_cd,uc,uc_unit,update_usr_id) VALUES (1,'H1','電力','kW','0001',12.34,'kWh','known'),(2,'H1','用力2','kW',NULL,NULL,'kWh','missing'),(3,'H1','用力3','kW',NULL,NULL,'kWh','blank')").execute(&mut *conn).await.unwrap();
        let rows=read_display_rows(&mut conn,"H1").await.unwrap();assert_eq!(rows.iter().map(|r|r.update_user_name.as_deref()).collect::<Vec<_>>(),vec![Some("名前"),Some("missing"),Some("blank")]);
        let snapshot=serde_json::to_value(&rows[0]).unwrap();let original:PowerRow=serde_json::from_value(snapshot).unwrap();
        sqlx::query("UPDATE user SET user_name='改名' WHERE user_id='known'").execute(&mut *conn).await.unwrap();
        let sql=format!("{SELECT_ROW} WHERE pu_num=1");let mut edit=sample();edit.original=original;edit.edited.pu_name="変更後".into();
        let mut tx=sqlx::Connection::begin(&mut *conn).await.unwrap();update_locked(&mut tx,&edit,"test").await.unwrap();assert_eq!(update_locked(&mut tx,&edit,"test").await.unwrap_err().0,StatusCode::CONFLICT);tx.rollback().await.unwrap();
        let after:PowerRow=sqlx::query_as(&sql).fetch_one(&mut *conn).await.unwrap();assert_eq!(after,edit.original);
    }
    #[tokio::test]
    #[ignore = "開発用 MySQL の一時テーブルが必要です"]
    async fn permissions_and_update_route(){
        dotenvy::dotenv().ok();let pool=MySqlPoolOptions::new().max_connections(1).connect(&env::var("DATABASE_URL").unwrap()).await.unwrap();
        let mut conn=pool.acquire().await.unwrap();
        for sql in [
            "CREATE TEMPORARY TABLE user (user_id VARCHAR(128),user_name VARCHAR(128),role_name VARCHAR(128))",
            "CREATE TEMPORARY TABLE role (roleName VARCHAR(128),save_authority_flag INT)",
            "CREATE TEMPORARY TABLE menu (menu_id VARCHAR(128),menu_name VARCHAR(128),path VARCHAR(128),parent_menu_id VARCHAR(128),sort_order INT)",
            "CREATE TEMPORARY TABLE role_menu (roleName VARCHAR(128),menu_id VARCHAR(128))",
            "CREATE TEMPORARY TABLE power_usage_unit (pu_num INT PRIMARY KEY,line_id VARCHAR(2) NOT NULL,pu_name VARCHAR(30) NOT NULL,pu_unit VARCHAR(8) NOT NULL,prts_cd VARCHAR(18),uc DECIMAL(16,5),uc_unit VARCHAR(8) NOT NULL,remark VARCHAR(200),remark_2 VARCHAR(200),update_time TIMESTAMP NULL,update_usr_id VARCHAR(20)) ENGINE=InnoDB",
            "INSERT INTO user VALUES ('reader','読取','R'),('writer','更新','W'),('other','他','X')",
            "INSERT INTO role VALUES ('R',0),('W',1),('X',1)",
            "INSERT INTO menu VALUES ('P','用力設定','PowerUsage',NULL,1)",
            "INSERT INTO role_menu VALUES ('R','P'),('W','P')",
            "INSERT INTO power_usage_unit (pu_num,line_id,pu_name,pu_unit,prts_cd,uc,uc_unit) VALUES (1,'H1','電力','kW','0001',12.34,'kWh')"
        ]{sqlx::query(sql).execute(&mut *conn).await.unwrap();}drop(conn);
        let state=AppState{pool,sessions:Arc::new(Mutex::new(HashMap::new()))};
        let make_headers=|id:&str|{state.sessions.lock().unwrap().insert(id.into(),Session{user_id:id.into(),expires:Instant::now()+Duration::from_secs(60)});let mut h=HeaderMap::new();h.insert(header::COOKIE,HeaderValue::from_str(&format!("pcdt_session={id}")).unwrap());h};
        assert_eq!(choices(State(state.clone()),HeaderMap::new()).await.err().unwrap().0,StatusCode::UNAUTHORIZED);
        assert_eq!(choices(State(state.clone()),make_headers("other")).await.err().unwrap().0,StatusCode::FORBIDDEN);
        assert_eq!(choices(State(state.clone()),make_headers("reader")).await.unwrap().0,vec!["H1"]);
        assert_eq!(update(State(state.clone()),make_headers("reader"),Json(sample())).await.err().unwrap().0,StatusCode::FORBIDDEN);
        let mut e=sample();e.edited.pu_name="更新後".into();assert_eq!(update(State(state.clone()),make_headers("writer"),Json(e)).await.unwrap(),StatusCode::NO_CONTENT);
    }
    #[tokio::test]
    #[ignore = "開発用 MySQL が必要です"]
    async fn inspect_development_schema() {
        dotenvy::dotenv().ok();
        let pool=MySqlPoolOptions::new().connect(&env::var("DATABASE_URL").unwrap()).await.unwrap();
        let columns:Vec<(String,String,Option<i64>,Option<i64>,Option<i64>,String)>=sqlx::query_as("SELECT CAST(column_name AS CHAR),CAST(data_type AS CHAR),CAST(character_maximum_length AS SIGNED),CAST(numeric_precision AS SIGNED),CAST(numeric_scale AS SIGNED),CAST(is_nullable AS CHAR) FROM information_schema.columns WHERE table_schema=DATABASE() AND table_name='power_usage_unit' ORDER BY ordinal_position").fetch_all(&pool).await.unwrap();
        println!("schema: {columns:?}");
        let menus:Vec<(String,Option<String>)>=sqlx::query_as("SELECT menu_name,path FROM menu WHERE menu_name LIKE '%用力%' OR LOWER(path) LIKE '%power%' ORDER BY path").fetch_all(&pool).await.unwrap();println!("menus: {menus:?}");
    }
}
