//! ユーザー・ロール・メニューと、ロール別メニュー割り当ての管理。

use super::*;

#[derive(Serialize, Deserialize, sqlx::FromRow)]
pub(super) struct Role { pub(super) role_name: String, description: Option<String>, save_authority_flag: i64 }
#[derive(Serialize, Deserialize, sqlx::FromRow)]
pub(crate) struct MasterUser { user_id: String, user_name: String, department: Option<String>, role_name: String }
#[derive(Debug, Serialize, Deserialize, sqlx::FromRow)]
pub(super) struct MasterMenu { pub(super) menu_id: String, menu_name: String, path: Option<String>, icon: Option<String>, sort_order: i64, is_group: i64, parent_menu_id: Option<String> }
#[derive(Deserialize)]
pub(super) struct RoleMenuAssignment { menu_ids: Vec<String> }

/// ロール名と保存権限の入力値を検証する。
fn validate_role(role: &Role) -> Result<(), ApiError> {
    if role.role_name.trim().is_empty() || role.role_name != role.role_name.trim() || role.role_name.len() > 128 || !matches!(role.save_authority_flag, 0 | 1) { return Err((StatusCode::BAD_REQUEST, "ロール名または保存権限が正しくありません")); }
    Ok(())
}
// ロールの参照と更新は、それぞれメニュー権限と保存権限を確認する。
pub(super) async fn list_roles(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<Vec<Role>>, ApiError> {
    authorize(&state, &headers, "RoleMaster", false).await?;
    let roles = sqlx::query_as::<_, Role>("SELECT roleName AS role_name, description, CAST(save_authority_flag AS SIGNED) AS save_authority_flag FROM role ORDER BY roleName").fetch_all(&state.pool).await.map_err(db_error)?;
    Ok(Json(roles))
}
pub(super) async fn create_role(State(state): State<AppState>, headers: HeaderMap, Json(role): Json<Role>) -> Result<StatusCode, ApiError> {
    authorize(&state, &headers, "RoleMaster", true).await?; validate_role(&role)?;
    sqlx::query("INSERT INTO role (roleName, description, save_authority_flag, entry_time, update_time) VALUES (?, ?, ?, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)").bind(&role.role_name).bind(&role.description).bind(role.save_authority_flag).execute(&state.pool).await.map_err(db_error)?;
    Ok(StatusCode::CREATED)
}
pub(super) async fn update_role(State(state): State<AppState>, headers: HeaderMap, Path(name): Path<String>, Json(role): Json<Role>) -> Result<StatusCode, ApiError> {
    authorize(&state, &headers, "RoleMaster", true).await?; validate_role(&role)?;
    if name != role.role_name { return Err((StatusCode::BAD_REQUEST, "ロール名は変更できません")); }
    let result = sqlx::query("UPDATE role SET description = ?, save_authority_flag = ?, update_time = CURRENT_TIMESTAMP WHERE roleName = ?").bind(&role.description).bind(role.save_authority_flag).bind(&name).execute(&state.pool).await.map_err(db_error)?;
    if result.rows_affected() == 0 { return Err((StatusCode::NOT_FOUND, "ロールが存在しないか変更がありません")); }
    Ok(StatusCode::NO_CONTENT)
}
pub(super) async fn delete_role(State(state): State<AppState>, headers: HeaderMap, Path(name): Path<String>, Json(_): Json<serde_json::Value>) -> Result<StatusCode, ApiError> {
    let identity = authorize(&state, &headers, "RoleMaster", true).await?;
    if identity.user.role_name == name { return Err((StatusCode::BAD_REQUEST, "自分のロールは削除できません")); }
    let result = sqlx::query("DELETE FROM role WHERE roleName = ?").bind(name).execute(&state.pool).await.map_err(db_error)?;
    if result.rows_affected() == 0 { return Err((StatusCode::NOT_FOUND, "ロールが存在しません")); }
    Ok(StatusCode::NO_CONTENT)
}
/// ユーザー ID・氏名・ロール名の必須項目と形式を検証する。
fn validate_user(user: &MasterUser) -> Result<(), ApiError> {
    if [&user.user_id, &user.user_name, &user.role_name].iter().any(|v| v.trim().is_empty() || *v != v.trim() || v.len() > 128) { return Err((StatusCode::BAD_REQUEST, "ユーザー ID、氏名、ロールを入力してください")); }
    Ok(())
}
// ユーザー管理画面と、ユーザーに割り当てるロールの選択肢を取得する。
pub(crate) async fn list_users(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<Vec<MasterUser>>, ApiError> {
    authorize(&state, &headers, "UserMaster", false).await?;
    let users = sqlx::query_as::<_, MasterUser>("SELECT user_id, user_name, department, role_name FROM user ORDER BY user_id").fetch_all(&state.pool).await.map_err(db_error)?;
    Ok(Json(users))
}
pub(super) async fn user_roles(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<Vec<Role>>, ApiError> {
    authorize(&state, &headers, "UserMaster", false).await?;
    Ok(Json(sqlx::query_as::<_, Role>("SELECT roleName AS role_name, description, CAST(save_authority_flag AS SIGNED) AS save_authority_flag FROM role ORDER BY roleName").fetch_all(&state.pool).await.map_err(db_error)?))
}
// メニューマスタとロール別メニュー設定の両方で同じ表示順を使用する。
const MENU_SELECT: &str = "SELECT menu_id, menu_name, path, icon, CAST(sort_order AS SIGNED) AS sort_order, CAST(is_group AS SIGNED) AS is_group, parent_menu_id FROM menu ORDER BY sort_order, menu_id";
pub(super) async fn list_menus(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<Vec<MasterMenu>>, ApiError> {
    authorize(&state, &headers, "MenuMaster", false).await?;
    Ok(Json(sqlx::query_as::<_, MasterMenu>(MENU_SELECT).fetch_all(&state.pool).await.map_err(db_error)?))
}
/// メニューの必須項目と、自分自身を親にする設定を検証する。
fn validate_menu(menu: &MasterMenu) -> Result<(), ApiError> {
    if menu.menu_id.trim().is_empty() || menu.menu_id != menu.menu_id.trim() || menu.menu_id.len() > 128 || menu.menu_name.trim().is_empty() || !matches!(menu.is_group, 0 | 1) || menu.parent_menu_id.as_deref() == Some(&menu.menu_id) { return Err((StatusCode::BAD_REQUEST, "メニュー ID、名前、グループまたは親メニューが正しくありません")); }
    Ok(())
}
/// 親がグループであることと、親子関係に循環がないことを確認する。
async fn check_parent(pool: &MySqlPool, menu: &MasterMenu) -> Result<(), ApiError> {
    if let Some(parent) = menu.parent_menu_id.as_deref().filter(|p| !p.is_empty()) {
        let rows = sqlx::query_as::<_, MasterMenu>(MENU_SELECT).fetch_all(pool).await.map_err(db_error)?;
        let mut next = Some(parent); let mut visited = std::collections::HashSet::new();
        while let Some(id) = next {
            if id == menu.menu_id || !visited.insert(id) { return Err((StatusCode::BAD_REQUEST, "親メニューに循環があります")); }
            let item = rows.iter().find(|m| m.menu_id == id).ok_or((StatusCode::BAD_REQUEST, "親メニューが存在しません"))?;
            if item.is_group != 1 { return Err((StatusCode::BAD_REQUEST, "親メニューにはグループを指定してください")); }
            next = item.parent_menu_id.as_deref().filter(|p| !p.is_empty());
        }
    }
    Ok(())
}
pub(super) async fn create_menu(State(state): State<AppState>, headers: HeaderMap, Json(menu): Json<MasterMenu>) -> Result<StatusCode, ApiError> {
    authorize(&state, &headers, "MenuMaster", true).await?; validate_menu(&menu)?; check_parent(&state.pool, &menu).await?;
    sqlx::query("INSERT INTO menu (menu_id, menu_name, path, icon, sort_order, is_group, parent_menu_id, entry_time, update_time) VALUES (?, ?, ?, ?, ?, ?, ?, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)")
        .bind(&menu.menu_id).bind(menu.menu_name.trim()).bind(if menu.is_group == 1 { None } else { menu.path.as_deref().filter(|s| !s.is_empty()) }).bind(&menu.icon).bind(menu.sort_order).bind(menu.is_group).bind(menu.parent_menu_id.as_deref().filter(|s| !s.is_empty())).execute(&state.pool).await.map_err(db_error)?;
    Ok(StatusCode::CREATED)
}
pub(super) async fn update_menu(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>, Json(menu): Json<MasterMenu>) -> Result<StatusCode, ApiError> {
    authorize(&state, &headers, "MenuMaster", true).await?; validate_menu(&menu)?;
    if id != menu.menu_id { return Err((StatusCode::BAD_REQUEST, "メニュー ID は変更できません")); }
    check_parent(&state.pool, &menu).await?;
    if menu.is_group == 0 {
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM menu WHERE parent_menu_id = ?").bind(&id).fetch_one(&state.pool).await.map_err(db_error)?;
        if count > 0 { return Err((StatusCode::BAD_REQUEST, "子メニューを持つグループは通常メニューに変更できません")); }
    }
    let result = sqlx::query("UPDATE menu SET menu_name = ?, path = ?, icon = ?, sort_order = ?, is_group = ?, parent_menu_id = ?, update_time = CURRENT_TIMESTAMP WHERE menu_id = ?")
        .bind(menu.menu_name.trim()).bind(if menu.is_group == 1 { None } else { menu.path.as_deref().filter(|s| !s.is_empty()) }).bind(&menu.icon).bind(menu.sort_order).bind(menu.is_group).bind(menu.parent_menu_id.as_deref().filter(|s| !s.is_empty())).bind(&id).execute(&state.pool).await.map_err(db_error)?;
    if result.rows_affected() == 0 { return Err((StatusCode::NOT_FOUND, "メニューが存在しないか変更がありません")); } Ok(StatusCode::NO_CONTENT)
}
pub(super) async fn delete_menu(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>, Json(_): Json<serde_json::Value>) -> Result<StatusCode, ApiError> {
    authorize(&state, &headers, "MenuMaster", true).await?;
    let result = sqlx::query("DELETE FROM menu WHERE menu_id = ?").bind(id).execute(&state.pool).await.map_err(db_error)?;
    if result.rows_affected() == 0 { return Err((StatusCode::NOT_FOUND, "メニューが存在しません")); } Ok(StatusCode::NO_CONTENT)
}
#[derive(Serialize)]
pub(super) struct RoleMenuOptions { pub(super) roles: Vec<Role>, pub(super) menus: Vec<MasterMenu> }
pub(super) async fn role_menu_options(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<RoleMenuOptions>, ApiError> {
    authorize(&state, &headers, "RoleMenuMaster", false).await?;
    let roles = sqlx::query_as::<_, Role>("SELECT roleName AS role_name, description, CAST(save_authority_flag AS SIGNED) AS save_authority_flag FROM role ORDER BY roleName").fetch_all(&state.pool).await.map_err(db_error)?;
    let menus = sqlx::query_as::<_, MasterMenu>(MENU_SELECT).fetch_all(&state.pool).await.map_err(db_error)?;
    Ok(Json(RoleMenuOptions { roles, menus }))
}
pub(super) async fn get_role_menus(State(state): State<AppState>, headers: HeaderMap, Path(name): Path<String>) -> Result<Json<Vec<String>>, ApiError> {
    authorize(&state, &headers, "RoleMenuMaster", false).await?;
    let ids = sqlx::query_scalar("SELECT menu_id FROM role_menu WHERE roleName = ? ORDER BY menu_id").bind(name).fetch_all(&state.pool).await.map_err(db_error)?;
    Ok(Json(ids))
}
/// 既存の割り当てとの差分を、同一トランザクション内で反映する。
/// マスタから消えた既存IDは維持できるが、新規に割り当てるIDは必ず検証する。
pub(super) async fn replace_role_menus(tx: &mut sqlx::Transaction<'_, MySql>, name: &str, ids: &[String]) -> Result<(), ApiError> {
    let exists: Option<String> = sqlx::query_scalar("SELECT roleName FROM role WHERE roleName = ? FOR UPDATE").bind(name).fetch_optional(&mut **tx).await.map_err(db_error)?;
    if exists.is_none() { return Err((StatusCode::BAD_REQUEST, "ロールが存在しません")); }
    let mut desired = std::collections::BTreeSet::new();
    for id in ids { if !desired.insert(id.clone()) { return Err((StatusCode::BAD_REQUEST, "メニューが重複しています")); } }
    let current: std::collections::BTreeSet<String> = sqlx::query_scalar("SELECT menu_id FROM role_menu WHERE roleName = ? ORDER BY menu_id FOR UPDATE").bind(name).fetch_all(&mut **tx).await.map_err(db_error)?.into_iter().collect();
    for id in desired.difference(&current) {
        let found: Option<String> = sqlx::query_scalar("SELECT menu_id FROM menu WHERE menu_id = ? FOR UPDATE").bind(id).fetch_optional(&mut **tx).await.map_err(db_error)?;
        if found.is_none() { return Err((StatusCode::BAD_REQUEST, "新たに指定したメニューが存在しません。再読み込みしてください")); }
    }
    for id in current.difference(&desired) { sqlx::query("DELETE FROM role_menu WHERE roleName = ? AND menu_id = ?").bind(name).bind(id).execute(&mut **tx).await.map_err(db_error)?; }
    for id in desired.difference(&current) { sqlx::query("INSERT INTO role_menu (roleName, menu_id, entry_time, update_time) VALUES (?, ?, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)").bind(name).bind(id).execute(&mut **tx).await.map_err(db_error)?; }
    Ok(())
}
/// ロール別メニューの変更を、権限確認後にまとめて確定する。
pub(super) async fn save_role_menus(State(state): State<AppState>, headers: HeaderMap, Path(name): Path<String>, Json(input): Json<RoleMenuAssignment>) -> Result<StatusCode, ApiError> {
    authorize(&state, &headers, "RoleMenuMaster", true).await?;
    if input.menu_ids.len() > 1000 { return Err((StatusCode::BAD_REQUEST, "メニューの件数が多すぎます")); }
    let mut tx = state.pool.begin().await.map_err(db_error)?;
    replace_role_menus(&mut tx, &name, &input.menu_ids).await?;
    tx.commit().await.map_err(db_error)?;
    Ok(StatusCode::NO_CONTENT)
}
// ユーザーの更新では ID を変更せず、削除ではログイン中の自分を対象にしない。
pub(crate) async fn create_user(State(state): State<AppState>, headers: HeaderMap, Json(user): Json<MasterUser>) -> Result<StatusCode, ApiError> {
    authorize(&state, &headers, "UserMaster", true).await?; validate_user(&user)?;
    sqlx::query("INSERT INTO user (user_id, user_name, department, role_name, entry_time, update_time) VALUES (?, ?, ?, ?, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)").bind(&user.user_id).bind(&user.user_name).bind(&user.department).bind(&user.role_name).execute(&state.pool).await.map_err(db_error)?;
    Ok(StatusCode::CREATED)
}
pub(crate) async fn update_user(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>, Json(user): Json<MasterUser>) -> Result<StatusCode, ApiError> {
    authorize(&state, &headers, "UserMaster", true).await?; validate_user(&user)?;
    if id != user.user_id { return Err((StatusCode::BAD_REQUEST, "ユーザー ID は変更できません")); }
    let result = sqlx::query("UPDATE user SET user_name = ?, department = ?, role_name = ?, update_time = CURRENT_TIMESTAMP WHERE user_id = ?").bind(&user.user_name).bind(&user.department).bind(&user.role_name).bind(&id).execute(&state.pool).await.map_err(db_error)?;
    if result.rows_affected() == 0 { return Err((StatusCode::NOT_FOUND, "ユーザーが存在しないか変更がありません")); }
    Ok(StatusCode::NO_CONTENT)
}
pub(super) async fn delete_user(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>, Json(_): Json<serde_json::Value>) -> Result<StatusCode, ApiError> {
    let identity = authorize(&state, &headers, "UserMaster", true).await?;
    if identity.user.user_id == id { return Err((StatusCode::BAD_REQUEST, "自分のユーザーは削除できません")); }
    let result = sqlx::query("DELETE FROM user WHERE user_id = ?").bind(id).execute(&state.pool).await.map_err(db_error)?;
    if result.rows_affected() == 0 { return Err((StatusCode::NOT_FOUND, "ユーザーが存在しません")); }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod role_menu_tests {
    use super::*;
    #[tokio::test]
    #[ignore = "開発用 MySQL の一時テーブルが必要です"]
    async fn existing_missing_menus_can_be_preserved_or_explicitly_removed() {
        dotenvy::dotenv().ok();
        let pool=MySqlPoolOptions::new().connect(&env::var("DATABASE_URL").unwrap()).await.unwrap();
        let mut conn=pool.acquire().await.unwrap();conn.close_on_drop();
        for sql in [
            "CREATE TEMPORARY TABLE role (roleName VARCHAR(128) PRIMARY KEY) ENGINE=InnoDB",
            "CREATE TEMPORARY TABLE menu (menu_id VARCHAR(128) PRIMARY KEY) ENGINE=InnoDB",
            "CREATE TEMPORARY TABLE role_menu (roleName VARCHAR(128),menu_id VARCHAR(128),entry_time DATETIME,update_time DATETIME,PRIMARY KEY(roleName,menu_id)) ENGINE=InnoDB",
            "INSERT INTO role VALUES ('test-role')",
            "INSERT INTO menu VALUES ('known'),('new')",
            "INSERT INTO role_menu VALUES ('test-role','known','2020-01-01','2020-01-01'),('test-role','missing','2020-01-01','2020-01-01')"
        ] {sqlx::query(sql).execute(&mut *conn).await.unwrap();}
        let mut tx=sqlx::Connection::begin(&mut *conn).await.unwrap();
        let expected=vec!["known".to_string(),"missing".to_string(),"new".to_string()];
        replace_role_menus(&mut tx,"test-role",&expected).await.unwrap();
        let after:Vec<String>=sqlx::query_scalar("SELECT menu_id FROM role_menu WHERE roleName='test-role' ORDER BY menu_id").fetch_all(&mut *tx).await.unwrap();assert_eq!(after,expected);
        let old_time:String=sqlx::query_scalar("SELECT CAST(entry_time AS CHAR) FROM role_menu WHERE roleName='test-role' AND menu_id='missing'").fetch_one(&mut *tx).await.unwrap();assert_eq!(old_time,"2020-01-01 00:00:00");
        let invalid=vec!["known".into(),"missing".into(),"new".into(),"not-assigned".into()];
        assert_eq!(replace_role_menus(&mut tx,"test-role",&invalid).await.unwrap_err().0,StatusCode::BAD_REQUEST);
        let unchanged:Vec<String>=sqlx::query_scalar("SELECT menu_id FROM role_menu WHERE roleName='test-role' ORDER BY menu_id").fetch_all(&mut *tx).await.unwrap();assert_eq!(unchanged,expected);
        replace_role_menus(&mut tx,"test-role",&["known".into(),"new".into()]).await.unwrap();
        let removed:Vec<String>=sqlx::query_scalar("SELECT menu_id FROM role_menu WHERE roleName='test-role' ORDER BY menu_id").fetch_all(&mut *tx).await.unwrap();assert_eq!(removed,vec!["known","new"]);
        tx.rollback().await.unwrap();
        let restored:Vec<String>=sqlx::query_scalar("SELECT menu_id FROM role_menu WHERE roleName='test-role' ORDER BY menu_id").fetch_all(&mut *conn).await.unwrap();assert_eq!(restored,vec!["known","missing"]);
    }
}
