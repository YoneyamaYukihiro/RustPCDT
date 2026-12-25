//! 単価マスタの一覧と Excel 入出力。
use super::*;
use axum::{extract::Multipart, body::Body};
use calamine::{Data, Reader, Xlsx};
use rust_decimal::{Decimal, prelude::ToPrimitive};
use rust_xlsxwriter::{Format, Workbook};
use std::{collections::HashSet, io::Cursor};

const MAX_FILE_SIZE: usize = 10 * 1024 * 1024;
const MAX_ROWS: usize = 100_000;

#[derive(Serialize, sqlx::FromRow)]
pub(super) struct UnitPrice {
    prts_cd: String,
    prts_name_j: Option<String>,
    uc: Option<String>,
    update_user_name: Option<String>,
    update_datetime: Option<String>,
}

#[derive(Debug)]
struct ImportRow { prts_cd: String, prts_name_j: Option<String>, uc: Option<Decimal> }

async fn read_rows(state: &AppState) -> Result<Vec<UnitPrice>, ApiError> {
    sqlx::query_as::<_, UnitPrice>("SELECT p.prts_cd, p.prts_name_j, CAST(p.uc AS CHAR) AS uc, COALESCE(NULLIF(TRIM(u.user_name),''),NULLIF(p.update_usr_id,'')) AS update_user_name, CAST(p.update_datetime AS CHAR) AS update_datetime FROM payment_uc_plus p LEFT JOIN user u ON u.user_id=p.update_usr_id ORDER BY p.prts_cd,p.seq")
        .fetch_all(&state.pool).await.map_err(db_error)
}

pub(super) async fn list(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<Vec<UnitPrice>>, ApiError> {
    authorize(&state, &headers, "PaymentUcPlusMaster", false).await?;
    Ok(Json(read_rows(&state).await?))
}

pub(super) async fn export(State(state): State<AppState>, headers: HeaderMap) -> Result<Response, ApiError> {
    authorize(&state, &headers, "PaymentUcPlusMaster", false).await?;
    let rows = read_rows(&state).await?;
    let mut workbook = Workbook::new();
    let sheet = workbook.add_worksheet();
    sheet.set_name("PaymentUcPlus").map_err(excel_error)?;
    let format = Format::new().set_num_format("0.00000");
    for (column, name) in ["prts_cd", "prts_name_j", "uc"].iter().enumerate() {
        sheet.write_string(0, column as u16, *name).map_err(excel_error)?;
    }
    for (i, row) in rows.iter().enumerate() {
        let n = (i + 1) as u32;
        sheet.write_string(n, 0, &row.prts_cd).map_err(excel_error)?;
        if let Some(name) = &row.prts_name_j { sheet.write_string(n, 1, name).map_err(excel_error)?; }
        if let Some(value) = &row.uc {
            let decimal = value.parse::<Decimal>().map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "単価を Excel に変換できません"))?;
            // Excel の数値は有効桁数が 15 桁のため、超える値は文字列で保持する。
            if decimal.normalize().mantissa().unsigned_abs().to_string().len() > 15 {
                sheet.write_string(n, 2, value).map_err(excel_error)?;
            } else {
                let number = decimal.to_f64().ok_or((StatusCode::INTERNAL_SERVER_ERROR, "単価を Excel に変換できません"))?;
                sheet.write_number_with_format(n, 2, number, &format).map_err(excel_error)?;
            }
        }
    }
    let bytes = workbook.save_to_buffer().map_err(excel_error)?;
    Response::builder().status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet")
        .header(header::CONTENT_DISPOSITION, "attachment; filename=payment_uc_plus.xlsx")
        .body(Body::from(bytes)).map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "Excel を出力できません"))
}

fn excel_error(error: rust_xlsxwriter::XlsxError) -> ApiError {
    tracing::error!(%error, "単価マスタの Excel 出力に失敗しました");
    (StatusCode::INTERNAL_SERVER_ERROR, "Excel を出力できません")
}

async fn upload(mut multipart: Multipart) -> Result<Vec<ImportRow>, ApiError> {
    let mut file = None;
    while let Some(field) = multipart.next_field().await.map_err(|_| (StatusCode::BAD_REQUEST, "ファイルを読み取れません"))? {
        if field.name() != Some("file") || file.is_some() { return Err((StatusCode::BAD_REQUEST, "ファイルを 1 件指定してください")); }
        let bytes = field.bytes().await.map_err(|_| (StatusCode::BAD_REQUEST, "ファイルを読み取れません"))?;
        if bytes.len() > MAX_FILE_SIZE { return Err((StatusCode::BAD_REQUEST, "ファイルは 10 MiB 以下にしてください")); }
        file = Some(bytes);
    }
    let bytes = file.ok_or((StatusCode::BAD_REQUEST, "Excel ファイルを指定してください"))?;
    parse_excel(&bytes)
}

fn parse_excel(bytes: &[u8]) -> Result<Vec<ImportRow>, ApiError> {
    let bad = (StatusCode::BAD_REQUEST, "Excel の内容が不正です。指定の形式と値を確認してください");
    let mut workbook: Xlsx<_> = Xlsx::new(Cursor::new(bytes)).map_err(|_| bad)?;
    let sheet = workbook.worksheet_range("PaymentUcPlus").map_err(|_| bad)?;
    let mut iter = sheet.rows();
    let headers = iter.next().ok_or(bad)?;
    for (index, expected) in ["prts_cd", "prts_name_j", "uc"].iter().enumerate() {
        if !headers.get(index).map(|c| c.to_string().trim().eq_ignore_ascii_case(expected)).unwrap_or(false) { return Err(bad); }
    }
    let mut rows = Vec::new();
    let mut keys = HashSet::new();
    for row in iter {
        let code = row.first().unwrap_or(&Data::Empty).to_string().trim().to_owned();
        if code.is_empty() { continue; }
        if code.chars().count() > 18 || !keys.insert(code.to_lowercase()) || rows.len() >= MAX_ROWS { return Err(bad); }
        let name = row.get(1).unwrap_or(&Data::Empty).to_string().trim().to_owned();
        if name.chars().count() > 40 { return Err(bad); }
        let price = row.get(2).unwrap_or(&Data::Empty).to_string().trim().to_owned();
        let uc = if price.is_empty() { None } else { Some(price.parse::<Decimal>().or_else(|_| Decimal::from_scientific(&price)).map_err(|_| bad)?) };
        if uc.is_some_and(|value| value.normalize().scale() > 5 || value.abs() >= Decimal::from(100_000_000_000i64)) { return Err(bad); }
        rows.push(ImportRow { prts_cd: code, prts_name_j: if name.is_empty() { None } else { Some(name) }, uc });
    }
    if rows.is_empty() { return Err((StatusCode::BAD_REQUEST, "取込対象のデータがありません")); }
    Ok(rows)
}

#[derive(Serialize)]
pub(super) struct Preview { count: usize }

pub(super) async fn preview(State(state): State<AppState>, headers: HeaderMap, multipart: Multipart) -> Result<Json<Preview>, ApiError> {
    authorize(&state, &headers, "PaymentUcPlusMaster", true).await?;
    let rows = upload(multipart).await?;
    Ok(Json(Preview { count: rows.len() }))
}

pub(super) async fn import(State(state): State<AppState>, headers: HeaderMap, multipart: Multipart) -> Result<Json<Preview>, ApiError> {
    let user = authorize(&state, &headers, "PaymentUcPlusMaster", true).await?.user.user_id;
    let rows = upload(multipart).await?;
    let count = rows.len();
    // すべて検証後に全件入れ替え、途中失敗時はトランザクションをロールバックする。
    let mut tx = state.pool.begin().await.map_err(db_error)?;
    replace_rows(&mut tx, rows, &user).await.map_err(db_error)?;
    tx.commit().await.map_err(db_error)?;
    Ok(Json(Preview { count }))
}

async fn replace_rows(conn: &mut sqlx::MySqlConnection, rows: Vec<ImportRow>, user: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM payment_uc_plus").execute(&mut *conn).await?;
    for row in rows {
        // SQLx の MySQL セッションは UTC のため、既存システムと同じ日本時間を保存する。
        sqlx::query("INSERT INTO payment_uc_plus (prts_cd,seq,valid_date,invalid_date,uc,prts_name_j,entry_datetime,update_datetime,update_usr_id) VALUES (?,1,TIMESTAMPADD(HOUR,9,UTC_TIMESTAMP()),NULL,?,?,TIMESTAMPADD(HOUR,9,UTC_TIMESTAMP()),TIMESTAMPADD(HOUR,9,UTC_TIMESTAMP()),?)")
            .bind(row.prts_cd).bind(row.uc).bind(row.prts_name_j).bind(user).execute(&mut *conn).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn excel_import_validates_headers_values_and_duplicates() {
        fn make(rows: &[(&str, &str)]) -> Vec<u8> {
            let mut workbook = Workbook::new();
            let sheet = workbook.add_worksheet(); sheet.set_name("PaymentUcPlus").unwrap();
            for (i, h) in ["prts_cd", "prts_name_j", "uc"].iter().enumerate() { sheet.write_string(0, i as u16, *h).unwrap(); }
            for (i, (code, price)) in rows.iter().enumerate() { sheet.write_string((i+1) as u32, 0, *code).unwrap(); sheet.write_string((i+1) as u32, 2, *price).unwrap(); }
            workbook.save_to_buffer().unwrap()
        }
        let rows = parse_excel(&make(&[("001", "12.34567")])).unwrap();
        assert_eq!(rows[0].prts_cd, "001"); assert_eq!(rows[0].uc.unwrap().to_string(), "12.34567");
        assert!(parse_excel(&make(&[("a", "bad")])).is_err());
        assert!(parse_excel(&make(&[("1234567890123456789", "1")])).is_err());
        assert!(parse_excel(&make(&[("a", "0.000001")])).is_err());
        assert!(parse_excel(&make(&[("a", "100000000000")])).is_err());
        assert!(parse_excel(&make(&[("a", "1"), ("A", "2")])).is_err());
        assert!(parse_excel(&make(&[])).is_err());
        assert!(parse_excel(b"not an excel file").is_err());
    }

    #[tokio::test]
    async fn import_requires_an_authenticated_session() {
        use tower::ServiceExt;
        let pool = MySqlPoolOptions::new().connect_lazy("mysql://test:test@127.0.0.1/test").unwrap();
        let state = AppState { pool, sessions: Arc::new(Mutex::new(HashMap::new())) };
        let app = Router::new().route("/api/unit-prices/import", post(import)).with_state(state);
        let request = axum::http::Request::builder().method("POST").uri("/api/unit-prices/import")
            .header(header::CONTENT_TYPE, "multipart/form-data; boundary=test")
            .body(Body::from("--test--\r\n")).unwrap();
        assert_eq!(app.oneshot(request).await.unwrap().status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    #[ignore = "開発用 MySQL が必要です"]
    async fn list_and_excel_against_development_db() {
        dotenvy::dotenv().ok();
        let pool = MySqlPoolOptions::new().connect(&env::var("DATABASE_URL").unwrap()).await.unwrap();
        let state = AppState { pool, sessions: Arc::new(Mutex::new(HashMap::new())) };
        let user: String = sqlx::query_scalar("SELECT U.user_id FROM user U JOIN role R ON U.role_name=R.roleName JOIN role_menu RM ON RM.roleName=R.roleName JOIN menu M ON M.menu_id=RM.menu_id WHERE LOWER(TRIM(BOTH '/' FROM M.path))='paymentucplusmaster' LIMIT 1")
            .fetch_one(&state.pool).await.expect("単価マスタの権限を持つユーザーが必要です");
        let login_response = login(State(state.clone()), HeaderMap::new(), Json(Login { user_id: user })).await.unwrap().into_response();
        let cookie = login_response.headers().get(header::SET_COOKIE).unwrap().to_str().unwrap().split(';').next().unwrap();
        let mut headers = HeaderMap::new(); headers.insert(header::COOKIE, HeaderValue::from_str(cookie).unwrap());
        let rows = list(State(state.clone()), headers.clone()).await.unwrap().0;
        let response = export(State(state), headers).await.unwrap();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let mut workbook: Xlsx<_> = Xlsx::new(Cursor::new(bytes)).unwrap();
        let sheet = workbook.worksheet_range("PaymentUcPlus").unwrap();
        assert_eq!(sheet.rows().count(), rows.len() + 1);
    }

    #[tokio::test]
    #[ignore = "開発用 MySQL が必要です"]
    async fn import_replaces_and_rolls_back_in_temporary_table() {
        use sqlx::Connection;
        dotenvy::dotenv().ok();
        let mut conn = sqlx::MySqlConnection::connect(&env::var("DATABASE_URL").unwrap()).await.unwrap();
        // 接続内の一時テーブルで本番テーブルを隠し、実データに触れず実際の SQL を検証する。
        sqlx::query("CREATE TEMPORARY TABLE payment_uc_plus (prts_cd VARCHAR(18) NOT NULL, seq DECIMAL(3,0) NOT NULL, valid_date DATETIME NULL, invalid_date DATETIME NULL, uc DECIMAL(16,5) NULL, prts_name_j VARCHAR(40) NULL, entry_datetime DATETIME NULL, update_datetime DATETIME NULL, update_usr_id VARCHAR(20) NULL, PRIMARY KEY (prts_cd, seq)) ENGINE=InnoDB").execute(&mut conn).await.unwrap();
        sqlx::query("INSERT INTO payment_uc_plus (prts_cd,seq,uc) VALUES ('old',1,10)").execute(&mut conn).await.unwrap();
        let mut tx = conn.begin().await.unwrap();
        replace_rows(&mut tx, vec![ImportRow { prts_cd: "new".into(), prts_name_j: Some("test".into()), uc: Some(Decimal::new(12345, 2)) }], "test").await.unwrap();
        let code: String = sqlx::query_scalar("SELECT prts_cd FROM payment_uc_plus").fetch_one(&mut *tx).await.unwrap();
        assert_eq!(code, "new");
        let differences: (i64, i64, i64) = sqlx::query_as("SELECT CAST(TIMESTAMPDIFF(SECOND,UTC_TIMESTAMP(),valid_date) AS SIGNED),CAST(TIMESTAMPDIFF(SECOND,UTC_TIMESTAMP(),entry_datetime) AS SIGNED),CAST(TIMESTAMPDIFF(SECOND,UTC_TIMESTAMP(),update_datetime) AS SIGNED) FROM payment_uc_plus").fetch_one(&mut *tx).await.unwrap();
        for difference in [differences.0, differences.1, differences.2] { assert!((difference - 9 * 3600).abs() <= 5); }
        tx.rollback().await.unwrap();
        let code: String = sqlx::query_scalar("SELECT prts_cd FROM payment_uc_plus").fetch_one(&mut conn).await.unwrap();
        assert_eq!(code, "old");
        let mut tx = conn.begin().await.unwrap();
        let duplicate = || ImportRow { prts_cd: "same".into(), prts_name_j: None, uc: None };
        assert!(replace_rows(&mut tx, vec![duplicate(), duplicate()], "test").await.is_err());
        tx.rollback().await.unwrap();
        let code: String = sqlx::query_scalar("SELECT prts_cd FROM payment_uc_plus").fetch_one(&mut conn).await.unwrap();
        assert_eq!(code, "old");
        sqlx::query("DROP TEMPORARY TABLE payment_uc_plus").execute(&mut conn).await.unwrap();
    }
}
