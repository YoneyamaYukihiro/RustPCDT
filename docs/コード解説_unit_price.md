# RustPCDT 単価マスタ：Rust（rs）とJavaScript（js）の連携解説

対象：`unit_price.rs` と `unit-price.js`。画面の初期構造とルーティングを確認するため、`index.html` と `main.rs` も参照します。

## 1. 全体構成

| 層 | 技術 | 役割 |
|---|---|---|
| 画面 | HTML | 検索ボタン、一覧表、Excel操作の要素を用意 |
| 画面制御 | JavaScript（`unit-price.js`） | イベント処理、API通信、DOM操作 |
| サーバー | Rust / Axum（`unit_price.rs`） | 権限確認、一覧API、Excel入出力、DB更新 |
| DB | MySQL | `payment_uc_plus`などのデータを保存 |

**基本的な流れ：** ブラウザのJavaScript → HTTP API → Rust → MySQL → RustのJSONレスポンス → JavaScript → HTMLの表。

Rustは一覧データをHTMLに変換せず、JSONで返します。HTMLの行とセルはJavaScriptがブラウザ内で生成します。

## 2. 画面を開く：`openUnitPrice()`（JavaScript）

```javascript
function openUnitPrice() {
  ++unitPriceRequest;
  unitPriceHasRows = false;
  unitPriceBusy = false;
  unitPriceRows.replaceChildren();
  unitPriceCount.textContent = '';
  unitPriceMessage.textContent = '';
  unitPriceFile.value = '';
  unitPriceControls();
}
```

前回の一覧、件数、メッセージ、選択ファイルを初期化し、ボタンの状態を更新します。この関数自体はAPIを呼びません。`app.js` の `openPage()` が単価マスタへ切り替える際に呼び出します。

## 3. 検索ボタンからRust APIを呼ぶ

### 3-1. HTML要素とイベントを結び付ける（JavaScript）

```javascript
const unitPriceSearch = document.querySelector('#unit-price-search');
unitPriceSearch.addEventListener('click', searchUnitPrices);
```

HTMLの`id="unit-price-search"`を持つ要素を取得し、クリック時に`searchUnitPrices()`を実行します。

### 3-2. APIへGETリクエストを送る（JavaScript）

```javascript
const response = await fetch('/api/unit-prices');
if (!response.ok) throw new Error(await response.text());
const rows = await response.json();
```

- `fetch()`：HTTP通信。ここでは`GET /api/unit-prices`。
- `response.ok`：HTTPステータスが成功範囲か確認。
- `response.json()`：レスポンス本文のJSONをJavaScriptの値へ変換。

### 3-3. Rustが権限確認し一覧を返す

```rust
pub(super) async fn list(
    State(state): State<AppState>,
    headers: HeaderMap
) -> Result<Json<Vec<UnitPrice>>, ApiError> {
    authorize(&state, &headers, "PaymentUcPlusMaster", false).await?;
    Ok(Json(read_rows(&state).await?))
}
```

1. `authorize()`でアクセス権限を確認。
2. `read_rows()`でMySQLを検索。
3. `Json(...)`でJSONレスポンスを返す。

`?`は成功時に値を取り出し、失敗時にはエラーを呼び出し元へ返します。

## 4. RustのDB検索：`read_rows()`

主要SQL：

```sql
SELECT
    p.prts_cd,
    p.prts_name_j,
    CAST(p.uc AS CHAR) AS uc,
    u.user_name AS update_user_name,
    CAST(p.update_datetime AS CHAR) AS update_datetime
FROM payment_uc_plus p
LEFT JOIN user u ON u.user_id = p.update_usr_id
ORDER BY p.prts_cd, p.seq;
```

`payment_uc_plus`から単価を取得し、`user`と結合して更新者名を付け、部品コード・連番順に並べます。SQLxの`query_as::<_, UnitPrice>()`と`fetch_all(&state.pool).await`で取得結果を構造体の一覧に変換します。

```rust
#[derive(Serialize, sqlx::FromRow)]
pub(super) struct UnitPrice {
    prts_cd: String,
    prts_name_j: Option<String>,
    uc: Option<String>,
    update_user_name: Option<String>,
    update_datetime: Option<String>,
}
```

- `struct`：データ構造を定義。
- `Option<String>`：値がある場合は`Some(...)`、ない場合は`None`。
- `Serialize`：JSONへの変換を可能にする。
- `sqlx::FromRow`：SQLの行から構造体を生成する。
- `Vec<UnitPrice>`：複数の単価レコードを保持する。
- `async` / `.await`：非同期のDB処理に使用する。
- `&AppState`：アプリ状態を参照する。
- `Result<T, E>`：成功結果とエラーを表す。

JSONレスポンス例（架空データ）：

```json
[
  {
    "prts_cd": "P001",
    "prts_name_j": "部品A",
    "uc": "123.45000",
    "update_user_name": "user01",
    "update_datetime": "2026-12-18 10:00:00"
  }
]
```

## 5. JavaScriptがHTMLを生成する場所

```javascript
unitPriceRows.replaceChildren();
rows.forEach((row, index) => {
  const tr = document.createElement('tr');
  for (const value of [
    index + 1,
    row.prts_cd,
    row.prts_name_j,
    row.uc,
    row.update_user_name,
    row.update_datetime
  ]) {
    const td = document.createElement('td');
    td.textContent = value ?? '';
    tr.append(td);
  }
  unitPriceRows.append(tr);
});
```

1. `replaceChildren()`で古い行を削除。
2. `forEach()`でJSON配列の各レコードを処理。
3. `createElement('tr')`で表の行を作成。
4. `createElement('td')`でセルを作成。
5. `textContent`で値をテキストとして設定（HTMLとして解釈しない）。
6. `append()`でセルを行へ、行を表へ追加。

生成されるDOMのイメージ：

```html
<tbody id="unit-price-rows">
  <tr>
    <td>1</td><td>P001</td><td>部品A</td>
    <td>123.45000</td><td>user01</td>
    <td>2026-12-18 10:00:00</td>
  </tr>
</tbody>
```

※これは説明用のHTML例です。初期状態の表の構造は `static/index.html` に定義されています。

検索処理では、`unitPriceRequest`を使って古い通信結果が後から届いた場合の表示更新を抑制します。また、`unitPriceBusy`で処理中のボタンを無効化し、取得件数とメッセージを更新します。

## 6. Excel出力：JavaScript → Rust → ダウンロード

| 順番 | 担当 | 処理 |
|---|---|---|
| 1 | JavaScript | Excel出力ボタンをクリック |
| 2 | JavaScript | `GET /api/unit-prices/excel` |
| 3 | Rust | `export()`で権限確認、`read_rows()`で検索 |
| 4 | Rust | `rust_xlsxwriter`で`PaymentUcPlus`シートを作成 |
| 5 | Rust | `.xlsx`のバイト列をHTTPレスポンスで返す |
| 6 | JavaScript | `response.blob()`と一時URLでダウンロード |

JavaScript側の主要コード：

```javascript
const response = await fetch('/api/unit-prices/excel');
if (!response.ok) throw new Error(await response.text());
const url = URL.createObjectURL(await response.blob());
const link = document.createElement('a');
link.href = url;
link.download = 'payment_uc_plus.xlsx';
link.click();
setTimeout(() => URL.revokeObjectURL(url), 1000);
```

Excelファイルは**Rust側**で生成し、JavaScriptはダウンロードを開始します。Rust側では単価を`Decimal`として扱い、Excelの数値有効桁数（15桁）を超える場合は文字列で書き込みます。

出力時の `export()` はDBを再検索します。画面で検索した後にデータが更新されると、画面に表示中の一覧とExcelの内容が異なる場合があります。部品コードは文字列として出力しますが、Excelで `001` を数値の `1` に変更して保存すると、取込時に元の先頭ゼロは復元できません。

## 7. Excel取込：事前検証 → 確認 → 全件入れ替え

### 7-1. JavaScriptがファイルを送る

```javascript
const file = unitPriceFile.files[0];
const body = new FormData();
body.append('file', file);
const response = await fetch('/api/unit-prices/preview', {
  method: 'POST', body
});
```

実際のコードでは`send(path)`という共通関数で送信しています。

### 7-2. RustがExcelを検証

`preview()` → `upload()` → `parse_excel()`の順に処理し、件数を返します。

| 検証項目 | 制限 |
|---|---|
| ファイルサイズ | 10 MiB以下 |
| 最大行数 | 100,000件 |
| シート名 | `PaymentUcPlus` |
| ヘッダー | `prts_cd`、`prts_name_j`、`uc` |
| 部品コード | 18文字以内 |
| 部品名称 | 40文字以内 |
| 単価 | 小数5桁以内、絶対値100,000,000,000未満 |
| 部品コード重複 | 大文字・小文字を区別せず禁止 |
| データ0件 | エラー |

部品コードが空の行は、部品名や単価に値があっても読み飛ばします。空の行を除いた取込対象が0件の場合はエラーです。重複の判定は、部品コードを小文字に変換して行います。

### 7-3. JavaScriptがユーザーに確認

```javascript
const preview = await send('/api/unit-prices/preview');
if (!confirm(`Excel の ${preview.count} 件で、現在の単価データを全件置き換えます。\nこの操作を実行しますか？`)) {
  return;
}
const result = await send('/api/unit-prices/import');
await searchUnitPrices();
```

確認後に再度Excelを送信し、Rust側でもファイルを再検証します。取込が成功したら一覧を再検索します。再検索に失敗した場合は、取込が完了したことと、一覧の再取得に失敗したことを併せて表示します。

この確認ダイアログはJavaScript側の制御です。`import()` APIはダイアログで確認済みかを判定しませんが、API側でログイン・メニュー権限・保存権限を確認します。`preview()` も保存権限を確認します。

### 7-4. Rustがトランザクションで更新

```rust
let rows = upload(multipart).await?;
let count = rows.len();
let mut tx = state.pool.begin().await.map_err(db_error)?;
replace_rows(&mut tx, rows, &user).await.map_err(db_error)?;
tx.commit().await.map_err(db_error)?;
Ok(Json(Preview { count }))
```

`replace_rows()`は次のSQLで既存データを全件削除します。

```sql
DELETE FROM payment_uc_plus;
```

その後、Excelの各行を`INSERT`します。登録時は`seq=1`、`invalid_date=NULL`、有効日・登録日時・更新日時には日本時間（UTC+09:00）の値を設定します。更新ユーザーIDにはログイン中のIDを設定し、`.bind()`で入力値をSQLへ渡しています。

**重要：これは差分更新ではなく全件入れ替えです。** Excelにない既存レコードも消え、Excelに含まれない既存の連番・有効期間・登録日時などは引き継がれません。途中失敗時はトランザクションでロールバックする設計ですが、DBがInnoDBなどのトランザクション対応エンジンであることが前提です。

## 8. RustとJavaScriptの対応表

| 機能 | JavaScript | Rust |
|---|---|---|
| 画面初期化 | `openUnitPrice()` | なし |
| 一覧検索 | `searchUnitPrices()` | `list()` |
| DB検索 | API呼び出しのみ | `read_rows()` |
| JSON | `response.json()`で受信 | `Json(...)`で返却 |
| HTML生成 | `createElement()`、`append()` | なし |
| Excel出力 | `fetch()`、`blob()` | `export()` |
| Excel受信・検証 | `FormData`で送信 | `upload()`、`parse_excel()` |
| 取込事前確認 | `confirm()` | `preview()` |
| Excel取込 | `/api/unit-prices/import`へPOST | `import()`、`replace_rows()` |

## 9. AI生成コードを保守するときのポイント

1. **DBアクセスはRust側**：JavaScriptから直接MySQLへ接続しません。
2. **表示変更は主にJavaScript/HTML側**：一覧列の追加はRustのJSON項目とJavaScriptの表示列の両方を確認します。
3. **SQL・取込仕様はRust側**：検索条件、Excelの列、検証条件、DB更新方法を変更する場合に確認します。
4. **権限確認はサーバー側が必須**：JavaScriptの`disabled`制御だけでは安全性を保証できません。Rust側でも`authorize()`を実行しています。
5. **全件削除に注意**：本番データでの取込テスト前にバックアップと業務仕様を確認してください。
6. **履歴・有効期間に注意**：`seq=1`、`invalid_date=NULL`、取込日時を有効日にする仕様が既存業務と合うか確認してください。
7. **同時取込に注意**：トランザクションだけでは複数ユーザーによる競合を完全には防げません。

## 10. まとめ

最も重要な一覧表示の流れは次の5段階です。

1. JavaScriptの`fetch()`がRust APIを呼び出す。
2. Rustの`read_rows()`がMySQLからデータを取得する。
3. Rustの`Json()`がJSONレスポンスを返す。
4. JavaScriptの`response.json()`がJSONを読み込む。
5. JavaScriptの`createElement()`がHTMLの表を生成する。

Excel出力では**Rustがファイルを作り、JavaScriptがダウンロード**します。Excel取込では**JavaScriptがファイルを送り、Rustが検証してDBを更新**します。

> **関連ファイル：** APIルートとRust関数の対応は `src/main.rs`、HTMLの初期構造は `static/index.html`、画面切替は `static/app.js` で確認できます。詳細は [コード解説_main.md](コード解説_main.md) を参照してください。

---

*出典：`src/unit_price.rs`、`static/unit-price.js`、`src/main.rs`、`static/index.html`、`static/app.js`。JSON・HTMLのデータ例は説明用です。*
