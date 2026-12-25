//! 装置マスタとレシピ設定の検索・更新。

use super::*;
use rust_decimal::Decimal;
use sqlx::MySqlConnection;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, sqlx::FromRow)]
pub struct WpDetail {
    wp_id: String, wp_name: Option<String>, line_id: Option<String>, sb_id: Option<String>, wp_pj_name: Option<String>,
    use_flag: Option<i64>, failure_rate: Option<String>, wp_category: Option<String>, sub_wp_category: Option<String>,
    op_area: Option<String>, layout_id: Option<String>, manufacture: Option<String>, model: Option<String>,
    entry_time: Option<String>, update_time: Option<String>, update_usr_id: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, sqlx::FromRow)]
pub struct Property { property_id: String, year: i64, property_name: Option<String>, value_wp: Option<String> }
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, sqlx::FromRow)]
pub struct Power { pu_num: i64, pu_name: Option<String>, pu_unit: Option<String>, value: Option<String> }
#[derive(Clone, Serialize, Deserialize)]
/// 装置の基本情報、最新年度の資産１件、待機用力をまとめた画面用データ。
pub struct WpFull { wp: WpDetail, property: Option<Property>, powers: Vec<Power>, #[serde(default)] update_user_name: Option<String> }
#[derive(Deserialize)]
/// 検索時の値と編集後の値。検索後の他ユーザーによる更新検出に使用する。
pub struct WpSave { original: WpFull, edited: WpFull }
#[derive(Deserialize)]
pub struct CategoryValues { wp_id: String, wp_pj_name: Option<String>, wp_category: Option<String>, op_area: Option<String> }
#[derive(Deserialize)]
pub struct CategoryEdit { original: CategoryValues, edited: CategoryValues }
#[derive(Deserialize)]
pub struct CategorySave { rows: Vec<CategoryEdit> }
#[derive(Serialize, sqlx::FromRow)]
pub struct WpChoice { line_id: String, sb_id: String }
#[derive(Serialize, sqlx::FromRow)]
pub struct RecipeChoice { line_id: String, sb_id: String, op_area: String, wp_id: String, wp_name: Option<String>, recipe_id: String }
#[derive(Deserialize)]
pub struct RecipeQuery { sb_id: String, wp_id: String, recipe_id: String }
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, sqlx::FromRow)]
pub struct Recipe { sb_id: String, wp_id: String, recipe_id: String, line_id: Option<String>, raw_proc_time: Option<String>, proc_interval_time: Option<String>, lot_size: Option<i64>, batch_size: Option<i64>, thickness: Option<String>, rf_time: Option<String>, update_time: Option<String>, update_user_name: Option<String> }
#[derive(Serialize, sqlx::FromRow)]
pub struct Usage { number: i64, code: Option<String>, value: Option<String> }
#[derive(Serialize)]
pub struct RecipeFull { recipe: Recipe, materials: Vec<Usage>, powers: Vec<Usage> }
#[derive(Deserialize)]
pub struct RecipeSave { original: Recipe, edited: Recipe }

/// 画面から受け取った十進数文字列を、精度を保ったまま変換する。
fn decimal(value: &Option<String>) -> Result<Option<Decimal>, ApiError> {
    value.as_ref().map(|v| v.parse::<Decimal>().map_err(|_| (StatusCode::BAD_REQUEST, "数値を確認してください"))).transpose()
}
fn nonnegative(value: &Option<String>) -> Result<Option<Decimal>, ApiError> {
    let result = decimal(value)?;
    if result.is_some_and(|n| n.is_sign_negative()) { return Err((StatusCode::BAD_REQUEST, "数値は 0 以上にしてください")); }
    Ok(result)
}
const WP_SQL: &str = "SELECT wp_id, wp_name, line_id, sb_id, wp_pj_name, CAST(use_flag AS SIGNED) AS use_flag, CAST(failure_rate AS CHAR) AS failure_rate, wp_category, sub_wp_category, op_area, layout_id, manufacture, model, CAST(entry_time AS CHAR) AS entry_time, CAST(update_time AS CHAR) AS update_time, update_usr_id FROM wp WHERE wp_id=?";
/// 装置と関連情報を取得する。更新時は対象行をロックして変更を確認する。
async fn read_wp(conn: &mut MySqlConnection, id: &str, lock: bool) -> Result<WpFull, ApiError> {
    let sql = format!("{WP_SQL}{}", if lock { " FOR UPDATE" } else { "" });
    let wp: WpDetail = sqlx::query_as(&sql).bind(id).fetch_optional(&mut *conn).await.map_err(db_error)?.ok_or((StatusCode::NOT_FOUND, "装置が見つかりません"))?;
    let prop_sql = format!("SELECT property_id, CAST(year AS SIGNED) AS year, property_name, CAST(value_wp AS CHAR) AS value_wp FROM wp_property WHERE wp_id=? ORDER BY year DESC, property_id LIMIT 1{}", if lock { " FOR UPDATE" } else { "" });
    let property = sqlx::query_as::<_, Property>(&prop_sql).bind(id).fetch_optional(&mut *conn).await.map_err(db_error)?;
    let power_sql = format!("SELECT CAST(A.pu_num AS SIGNED) AS pu_num, A.pu_name, A.pu_unit, CAST(C.value AS CHAR) AS value FROM power_usage_unit A LEFT JOIN wp B ON A.line_id=B.line_id LEFT JOIN wp_power_usage C ON A.pu_num=C.pu_num AND B.wp_id=C.wp_id WHERE A.line_id=? AND B.wp_id=? ORDER BY A.pu_num{}", if lock { " FOR UPDATE" } else { "" });
    let powers = sqlx::query_as::<_, Power>(&power_sql).bind(&wp.line_id).bind(id).fetch_all(&mut *conn).await.map_err(db_error)?;
    Ok(WpFull { wp, property, powers, update_user_name: None })
}
/// 装置マスタのライン・工程の選択肢を返す。
pub async fn wp_choices(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<Vec<WpChoice>>, ApiError> {
    authorize(&state, &headers, "WpMaster", false).await?;
    Ok(Json(sqlx::query_as::<_, WpChoice>("SELECT DISTINCT line_id, sb_id FROM wp WHERE line_id IS NOT NULL AND sb_id IS NOT NULL ORDER BY line_id,sb_id").fetch_all(&state.pool).await.map_err(db_error)?))
}
/// 装置 ID に対応する編集用データを返す。
pub async fn wp_detail(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>) -> Result<Json<WpFull>, ApiError> {
    authorize(&state, &headers, "WpMaster", false).await?;
    let mut conn = state.pool.acquire().await.map_err(db_error)?;
    let mut result=read_wp(&mut conn, &id, false).await?;
    result.update_user_name=resolve_update_user(&mut conn,result.wp.update_usr_id.as_deref()).await?;
    Ok(Json(result))
}
async fn resolve_update_user(conn:&mut MySqlConnection,id:Option<&str>)->Result<Option<String>,ApiError>{
    let Some(id)=id.filter(|id|!id.trim().is_empty()) else {return Ok(None)};
    let name:Option<String>=sqlx::query_scalar("SELECT COALESCE(NULLIF(TRIM(user_name),''),user_id) FROM user WHERE user_id=?").bind(id).fetch_optional(conn).await.map_err(db_error)?;
    Ok(Some(name.unwrap_or_else(||id.to_string())))
}
/// 表示ページで変更された装置の分類を一括更新する。
/// 装置 ID 順に処理し、検索時の値と一致しない行があれば全件をロールバックする。
pub async fn save_categories(State(state): State<AppState>, headers: HeaderMap, Json(mut input): Json<CategorySave>) -> Result<StatusCode, ApiError> {
    let user = authorize(&state, &headers, "WpMaster", true).await?.user.user_id;
    if input.rows.is_empty() || input.rows.len() > 100 { return Err((StatusCode::BAD_REQUEST, "更新対象を確認してください")); }
    input.rows.sort_by(|a, b| a.original.wp_id.cmp(&b.original.wp_id));
    if input.rows.windows(2).any(|w| w[0].original.wp_id == w[1].original.wp_id) { return Err((StatusCode::BAD_REQUEST, "装置が重複しています")); }
    let mut tx = state.pool.begin().await.map_err(db_error)?;
    for row in input.rows {
        let o = row.original; let e = row.edited;
        if o.wp_id != e.wp_id || e.wp_id.is_empty() || [&e.wp_pj_name, &e.wp_category, &e.op_area].iter().any(|v| v.as_deref().unwrap_or("").trim().is_empty()) { return Err((StatusCode::BAD_REQUEST, "装置表示名・カテゴリ・エリアを入力してください")); }
        let result = sqlx::query("UPDATE wp SET wp_pj_name=?,wp_category=?,op_area=?,update_time=CURRENT_TIMESTAMP,update_usr_id=? WHERE wp_id=? AND wp_pj_name <=> ? AND wp_category <=> ? AND op_area <=> ?")
            .bind(&e.wp_pj_name).bind(&e.wp_category).bind(&e.op_area).bind(&user).bind(&e.wp_id).bind(&o.wp_pj_name).bind(&o.wp_category).bind(&o.op_area).execute(&mut *tx).await.map_err(db_error)?;
        if result.rows_affected() != 1 { return Err((StatusCode::CONFLICT, "装置情報が変更されました。再検索してください")); }
    }
    tx.commit().await.map_err(db_error)?; Ok(StatusCode::NO_CONTENT)
}
/// 装置の基本情報・資産・待機用力を一つのトランザクションで更新する。
/// 検索時の状態が現在の DB と異なる場合は競合として拒否する。
pub async fn save_wp(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>, Json(input): Json<WpSave>) -> Result<StatusCode, ApiError> {
    let user = authorize(&state, &headers, "WpMaster", true).await?.user.user_id;
    let w = &input.edited.wp;
    if id != w.wp_id || id != input.original.wp.wp_id || w.wp_pj_name.as_deref().unwrap_or("").trim().is_empty() || w.wp_category.as_deref().unwrap_or("").trim().is_empty() || w.op_area.as_deref().unwrap_or("").trim().is_empty() || !matches!(w.use_flag, Some(0) | Some(1)) { return Err((StatusCode::BAD_REQUEST, "PCDT装置名、カテゴリ、エリア、使用フラグを確認してください")); }
    let failure = nonnegative(&w.failure_rate)?;
    if let Some(p) = &input.edited.property { if p.property_id.trim().is_empty() || p.year < 0 { return Err((StatusCode::BAD_REQUEST, "資産情報を確認してください")); } decimal(&p.value_wp)?; }
    for power in &input.edited.powers { nonnegative(&power.value)?; }
    if input.edited.powers.iter().map(|p| p.pu_num).collect::<Vec<_>>() != input.original.powers.iter().map(|p| p.pu_num).collect::<Vec<_>>() { return Err((StatusCode::BAD_REQUEST, "待機用力の項目が一致しません")); }
    let mut tx = state.pool.begin().await.map_err(db_error)?;
    let current = read_wp(&mut tx, &id, true).await?;
    if current.wp != input.original.wp || current.property != input.original.property || current.powers != input.original.powers { return Err((StatusCode::CONFLICT, "装置情報が更新されています。再選択してください")); }
    sqlx::query("UPDATE wp SET wp_pj_name=?, use_flag=?, failure_rate=?, wp_category=?, sub_wp_category=?, op_area=?, layout_id=?, manufacture=?, model=?, update_time=CURRENT_TIMESTAMP, update_usr_id=? WHERE wp_id=?")
        .bind(&w.wp_pj_name).bind(w.use_flag).bind(failure).bind(&w.wp_category).bind(&w.sub_wp_category).bind(&w.op_area).bind(&w.layout_id).bind(&w.manufacture).bind(&w.model).bind(&user).bind(&id).execute(&mut *tx).await.map_err(db_error)?;
    if input.edited.property != input.original.property { if let Some(p) = &input.edited.property {
        if input.original.property.as_ref().map(|old| (&old.property_id, old.year)) != Some((&p.property_id, p.year)) {
            let exists: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM wp_property WHERE wp_id=? AND property_id=? AND year=?").bind(&id).bind(&p.property_id).bind(p.year).fetch_one(&mut *tx).await.map_err(db_error)?;
            if exists > 0 { return Err((StatusCode::CONFLICT, "指定した資産は既に存在します。再選択してください")); }
        }
        sqlx::query("INSERT INTO wp_property (wp_id,property_id,year,property_name,value_wp,update_time,update_usr_id) VALUES (?,?,?,?,?,CURRENT_TIMESTAMP,?) ON DUPLICATE KEY UPDATE property_name=VALUES(property_name),value_wp=VALUES(value_wp),update_time=CURRENT_TIMESTAMP,update_usr_id=VALUES(update_usr_id)").bind(&id).bind(&p.property_id).bind(p.year).bind(&p.property_name).bind(decimal(&p.value_wp)?).bind(&user).execute(&mut *tx).await.map_err(db_error)?;
    } }
    for (new, old) in input.edited.powers.iter().zip(&input.original.powers) { if new.value != old.value { sqlx::query("INSERT INTO wp_power_usage (wp_id,pu_num,value,update_time,update_usr_id) VALUES (?,?,?,CURRENT_TIMESTAMP,?) ON DUPLICATE KEY UPDATE value=VALUES(value),update_time=CURRENT_TIMESTAMP,update_usr_id=VALUES(update_usr_id)").bind(&id).bind(new.pu_num).bind(nonnegative(&new.value)?).bind(&user).execute(&mut *tx).await.map_err(db_error)?; } }
    tx.commit().await.map_err(db_error)?; Ok(StatusCode::NO_CONTENT)
}
/// 使用中の装置に紐づくレシピの階層選択肢を返す。
pub async fn recipe_choices(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<Vec<RecipeChoice>>, ApiError> {
    authorize(&state, &headers, "RecipeSetting", false).await?;
    let sql = "SELECT DISTINCT w.line_id,w.sb_id,w.op_area,w.wp_id,w.wp_name,r.recipe_id FROM wp w JOIN recipe r ON r.wp_id=w.wp_id AND r.sb_id=w.sb_id WHERE w.use_flag=1 AND w.wp_type_flag=1 AND w.line_id IS NOT NULL AND w.sb_id IS NOT NULL AND w.op_area IS NOT NULL ORDER BY w.line_id,w.sb_id,w.op_area,w.wp_id,r.recipe_id";
    Ok(Json(sqlx::query_as::<_, RecipeChoice>(sql).fetch_all(&state.pool).await.map_err(db_error)?))
}
const RECIPE_SQL: &str = "SELECT r.sb_id,r.wp_id,r.recipe_id,r.line_id,CAST(r.raw_proc_time AS CHAR) AS raw_proc_time,CAST(r.proc_interval_time AS CHAR) AS proc_interval_time,CAST(r.lot_size AS SIGNED) AS lot_size,CAST(r.batch_size AS SIGNED) AS batch_size,CAST(r.thickness AS CHAR) AS thickness,CAST(r.rf_time AS CHAR) AS rf_time,CAST(r.update_time AS CHAR) AS update_time,COALESCE(NULLIF(TRIM(u.user_name),''),NULLIF(r.update_usr_id,'')) AS update_user_name FROM recipe r LEFT JOIN user u ON u.user_id=r.update_usr_id WHERE r.sb_id=? AND r.wp_id=? AND r.recipe_id=?";
async fn read_recipe(conn: &mut MySqlConnection, q: &RecipeQuery, lock: bool) -> Result<Recipe, ApiError> {
    let sql = format!("{RECIPE_SQL}{}", if lock { " FOR UPDATE" } else { "" });
    sqlx::query_as::<_, Recipe>(&sql).bind(&q.sb_id).bind(&q.wp_id).bind(&q.recipe_id).fetch_optional(conn).await.map_err(db_error)?.ok_or((StatusCode::NOT_FOUND, "レシピが見つかりません"))
}
/// レシピの基本情報と、表示専用の材料・電力使用量を返す。
pub async fn recipe_detail(State(state): State<AppState>, headers: HeaderMap, Query(q): Query<RecipeQuery>) -> Result<Json<RecipeFull>, ApiError> {
    authorize(&state, &headers, "RecipeSetting", false).await?;
    let mut conn = state.pool.acquire().await.map_err(db_error)?;
    let recipe = read_recipe(&mut conn, &q, false).await?;
    let materials = sqlx::query_as::<_, Usage>("SELECT CAST(mu_num AS SIGNED) AS number, prts_cd AS code, CAST(value AS CHAR) AS value FROM recipe_material_usage WHERE wp_id=? AND recipe_id=? ORDER BY mu_num").bind(&q.wp_id).bind(&q.recipe_id).fetch_all(&mut *conn).await.map_err(db_error)?;
    let powers = sqlx::query_as::<_, Usage>("SELECT CAST(pu_num AS SIGNED) AS number, NULL AS code, CAST(value AS CHAR) AS value FROM recipe_power_usage WHERE wp_id=? AND recipe_id=? ORDER BY pu_num").bind(&q.wp_id).bind(&q.recipe_id).fetch_all(&mut *conn).await.map_err(db_error)?;
    Ok(Json(RecipeFull { recipe, materials, powers }))
}
/// レシピの編集前の値を照合してから、基本情報を更新する。
pub async fn save_recipe(State(state): State<AppState>, headers: HeaderMap, Json(input): Json<RecipeSave>) -> Result<StatusCode, ApiError> {
    let user = authorize(&state, &headers, "RecipeSetting", true).await?.user.user_id;
    let r = &input.edited; let o = &input.original;
    if r.sb_id != o.sb_id || r.wp_id != o.wp_id || r.recipe_id != o.recipe_id || r.sb_id.is_empty() || r.wp_id.is_empty() || r.recipe_id.is_empty() || r.lot_size.is_some_and(|n| n < 0 || n > i32::MAX as i64) || r.batch_size.is_some_and(|n| n < 0 || n > i32::MAX as i64) { return Err((StatusCode::BAD_REQUEST, "レシピ情報を確認してください")); }
    let (raw, interval, thickness, rf) = (nonnegative(&r.raw_proc_time)?, nonnegative(&r.proc_interval_time)?, nonnegative(&r.thickness)?, nonnegative(&r.rf_time)?);
    let q = RecipeQuery { sb_id: r.sb_id.clone(), wp_id: r.wp_id.clone(), recipe_id: r.recipe_id.clone() };
    let mut tx = state.pool.begin().await.map_err(db_error)?;
    if read_recipe(&mut tx, &q, true).await? != *o { return Err((StatusCode::CONFLICT, "レシピが更新されています。再検索してください")); }
    sqlx::query("UPDATE recipe SET raw_proc_time=?,proc_interval_time=?,lot_size=?,batch_size=?,thickness=?,rf_time=?,update_time=CURRENT_TIMESTAMP,update_usr_id=? WHERE sb_id=? AND wp_id=? AND recipe_id=?").bind(raw).bind(interval).bind(r.lot_size).bind(r.batch_size).bind(thickness).bind(rf).bind(user).bind(&r.sb_id).bind(&r.wp_id).bind(&r.recipe_id).execute(&mut *tx).await.map_err(db_error)?;
    tx.commit().await.map_err(db_error)?; Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    #[ignore = "開発用 MySQL の一時テーブルが必要です"]
    async fn updater_name_uses_id_when_user_missing() {
        dotenvy::dotenv().ok();let pool=MySqlPoolOptions::new().connect(&env::var("DATABASE_URL").unwrap()).await.unwrap();let mut conn=pool.acquire().await.unwrap();conn.close_on_drop();
        sqlx::query("CREATE TEMPORARY TABLE user (user_id VARCHAR(20) PRIMARY KEY,user_name VARCHAR(128))").execute(&mut *conn).await.unwrap();
        sqlx::query("INSERT INTO user VALUES ('known','更新者名'),('blank','')").execute(&mut *conn).await.unwrap();
        assert_eq!(resolve_update_user(&mut conn,Some("known")).await.unwrap().as_deref(),Some("更新者名"));
        assert_eq!(resolve_update_user(&mut conn,Some("missing")).await.unwrap().as_deref(),Some("missing"));
        assert_eq!(resolve_update_user(&mut conn,Some("blank")).await.unwrap().as_deref(),Some("blank"));
        assert_eq!(resolve_update_user(&mut conn,None).await.unwrap(),None);
    }
    #[test]
    fn wp_search_accepts_empty_and_selected_use_flag() {
        for (query, expected) in [
            ("/api/wp?line_id=&sb_id=&use_flag=&offset=0", None),
            ("/api/wp?offset=0", None),
            ("/api/wp?use_flag=0", Some(0)),
            ("/api/wp?use_flag=1", Some(1)),
        ] {
            let uri = query.parse().unwrap();
            let Query(filter) = Query::<WpFilter>::try_from_uri(&uri).unwrap();
            assert_eq!(filter.use_flag, expected);
        }
        let uri = "/api/wp?use_flag=invalid".parse().unwrap();
        assert!(Query::<WpFilter>::try_from_uri(&uri).is_err());
    }
    #[tokio::test]
    #[ignore = "開発用 MySQL が必要です"]
    async fn equipment_and_recipe_read_queries() {
        dotenvy::dotenv().ok();
        let pool = MySqlPoolOptions::new().connect(&env::var("DATABASE_URL").unwrap()).await.unwrap();
        let state = AppState { pool, sessions: Arc::new(Mutex::new(HashMap::new())) };
        for page in ["WpMaster", "RecipeSetting"] {
            let user_id: String = sqlx::query_scalar("SELECT U.user_id FROM user U JOIN role R ON U.role_name=R.roleName JOIN role_menu RM ON RM.roleName=R.roleName JOIN menu M ON M.menu_id=RM.menu_id WHERE LOWER(TRIM(BOTH '/' FROM M.path))=LOWER(?) LIMIT 1").bind(page).fetch_one(&state.pool).await.unwrap();
            let response = login(State(state.clone()), HeaderMap::new(), Json(Login { user_id })).await.unwrap().into_response();
            let cookie = response.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap();
            let mut headers = HeaderMap::new(); headers.insert(header::COOKIE, HeaderValue::from_str(cookie).unwrap());
            if page == "WpMaster" {
                assert!(!wp_choices(State(state.clone()), headers.clone()).await.unwrap().0.is_empty());
                for query in ["/api/wp?line_id=&sb_id=&use_flag=&offset=0", "/api/wp?use_flag=0", "/api/wp?use_flag=1"] {
                    let uri = query.parse().unwrap();
                    let filter = Query::<WpFilter>::try_from_uri(&uri).unwrap();
                    let _ = list_wp(State(state.clone()), headers.clone(), filter).await.unwrap();
                }
                let id: String = sqlx::query_scalar("SELECT wp_id FROM wp WHERE line_id IS NOT NULL LIMIT 1").fetch_one(&state.pool).await.unwrap();
                let _ = wp_detail(State(state.clone()), headers, Path(id.clone())).await.unwrap();
                let mut tx = state.pool.begin().await.unwrap(); let _ = read_wp(&mut tx, &id, true).await.unwrap(); tx.rollback().await.unwrap();
            } else {
                let choices = recipe_choices(State(state.clone()), headers.clone()).await.unwrap().0;
                let c = choices.first().expect("レシピが必要です");
                let q = RecipeQuery { sb_id: c.sb_id.clone(), wp_id: c.wp_id.clone(), recipe_id: c.recipe_id.clone() };
                let _ = recipe_detail(State(state.clone()), headers, Query(RecipeQuery { sb_id:q.sb_id.clone(), wp_id:q.wp_id.clone(), recipe_id:q.recipe_id.clone() })).await.unwrap();
                let mut tx = state.pool.begin().await.unwrap(); let _ = read_recipe(&mut tx, &q, true).await.unwrap(); tx.rollback().await.unwrap();
            }
        }
    }
    #[tokio::test]
    #[ignore = "開発用 MySQL が必要です"]
    async fn stale_equipment_and_recipe_are_rejected() {
        dotenvy::dotenv().ok();
        let pool = MySqlPoolOptions::new().connect(&env::var("DATABASE_URL").unwrap()).await.unwrap();
        let state = AppState { pool, sessions: Arc::new(Mutex::new(HashMap::new())) };
        for page in ["WpMaster", "RecipeSetting"] {
            let user_id: String = sqlx::query_scalar("SELECT U.user_id FROM user U JOIN role R ON U.role_name=R.roleName JOIN role_menu RM ON RM.roleName=R.roleName JOIN menu M ON M.menu_id=RM.menu_id WHERE R.save_authority_flag=1 AND LOWER(TRIM(BOTH '/' FROM M.path))=LOWER(?) LIMIT 1").bind(page).fetch_one(&state.pool).await.unwrap();
            let response = login(State(state.clone()), HeaderMap::new(), Json(Login { user_id })).await.unwrap().into_response();
            let cookie = response.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap();
            let mut headers = HeaderMap::new(); headers.insert(header::COOKIE, HeaderValue::from_str(cookie).unwrap());
            if page == "WpMaster" {
                let id: String = sqlx::query_scalar("SELECT wp_id FROM wp WHERE wp_pj_name IS NOT NULL AND wp_pj_name<>'' AND wp_category IS NOT NULL AND wp_category<>'' AND op_area IS NOT NULL AND op_area<>'' AND use_flag IN (0,1) LIMIT 1").fetch_one(&state.pool).await.unwrap();
                let full = wp_detail(State(state.clone()), headers.clone(), Path(id.clone())).await.unwrap().0;
                let mut original = full.clone(); original.wp.update_usr_id = Some("__stale_test__".into());
                let mut edited = full; edited.wp.failure_rate = None; for p in &mut edited.powers { p.value = None; }
                assert_eq!(save_wp(State(state.clone()), headers, Path(id), Json(WpSave { original, edited })).await.unwrap_err().0, StatusCode::CONFLICT);
            } else {
                let choices = recipe_choices(State(state.clone()), headers.clone()).await.unwrap().0;
                let c = choices.first().unwrap();
                let q = RecipeQuery { sb_id:c.sb_id.clone(), wp_id:c.wp_id.clone(), recipe_id:c.recipe_id.clone() };
                let full = recipe_detail(State(state.clone()), headers.clone(), Query(q)).await.unwrap().0;
                let mut original = full.recipe.clone(); original.update_time = Some("__stale_test__".into());
                let mut edited = full.recipe; edited.raw_proc_time=None; edited.proc_interval_time=None; edited.thickness=None; edited.rf_time=None; edited.lot_size=None; edited.batch_size=None;
                assert_eq!(save_recipe(State(state.clone()), headers, Json(RecipeSave { original, edited })).await.unwrap_err().0, StatusCode::CONFLICT);
            }
        }
    }
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct WpFilter {
    line_id: Option<String>,
    sb_id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_optional_use_flag")]
    use_flag: Option<i32>,
    offset: Option<u32>,
}

// 「すべて」の空文字を条件なしとして扱い、数値以外は従来どおり拒否する。
fn deserialize_optional_use_flag<'de, D>(deserializer: D) -> Result<Option<i32>, D::Error>
where D: serde::Deserializer<'de> {
    let value = Option::<String>::deserialize(deserializer)?;
    match value.as_deref() {
        None | Some("") => Ok(None),
        Some(value) => value.parse().map(Some).map_err(serde::de::Error::custom),
    }
}
#[derive(Debug, Serialize, sqlx::FromRow)]
struct Wp { wp_id: String, wp_name: Option<String>, wp_pj_name: Option<String>, line_id: Option<String>, sb_id: Option<String>, wp_category: Option<String>, sub_wp_category: Option<String>, op_area: Option<String>, use_flag: Option<i64> }
#[derive(Serialize)]
pub(super) struct WpPage { items: Vec<Wp>, has_more: bool }

/// ライン・工程・使用フラグで装置を絞り込み、100 件ずつ返す。
/// 次ページの有無を判定するために最大 101 件取得する。
pub(super) async fn list_wp(State(state): State<AppState>, headers: HeaderMap, Query(filter): Query<WpFilter>) -> Result<Json<WpPage>, ApiError> {
    let user_id = session_user(&state, &headers)?;
    let identity = identity(&state, &user_id).await?;
    if !identity.menus.iter().any(|m| m.path.as_deref().map(|p| p.trim_matches('/').eq_ignore_ascii_case("WpMaster")).unwrap_or(false)) { return Err((StatusCode::FORBIDDEN, "装置マスタの閲覧権限がありません")); }
    if !matches!(filter.use_flag, None | Some(0) | Some(1)) { return Err((StatusCode::BAD_REQUEST, "使用フラグは 0 または 1 を指定してください")); }
    let mut query = QueryBuilder::<MySql>::new("SELECT wp_id, wp_name, wp_pj_name, line_id, sb_id, wp_category, sub_wp_category, op_area, CAST(use_flag AS SIGNED) AS use_flag FROM wp WHERE 1=1");
    if let Some(line) = filter.line_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) { query.push(" AND line_id = ").push_bind(line); }
    if let Some(sb) = filter.sb_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) { query.push(" AND sb_id = ").push_bind(sb); }
    if let Some(flag) = filter.use_flag { query.push(" AND use_flag = ").push_bind(flag); }
    query.push(" ORDER BY wp_id LIMIT 101 OFFSET ").push_bind(filter.offset.unwrap_or(0));
    let mut items = query.build_query_as::<Wp>().fetch_all(&state.pool).await.map_err(db_error)?;
    let has_more = items.len() > 100; items.truncate(100);
    Ok(Json(WpPage { items, has_more }))
}
