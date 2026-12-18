# RustPCDT：`main.rs` と `index.html` の解説

> 対象は提供された **`main.rs` と `index.html` の2ファイルのみ**です。ほかのソースファイルの内部処理は解説対象に含めません。コードは読みやすさのため一部抜粋・整形しています。

## 1. 2ファイルの役割

| ファイル | 役割 |
|---|---|
| `main.rs` | Rust/AxumのWebサーバー起動、URLと処理関数の対応付け、DB接続、ログイン・権限確認、アクセスログ、HTML/CSS/JSの配信 |
| `index.html` | ログイン画面、メニュー、各機能の入力欄・ボタン・一覧表など、ブラウザ画面の構造を定義 |

`main.rs`はHTTPリクエストを受け取り、`index.html`をブラウザに返します。`index.html`には画面要素が定義されており、JavaScriptを読み込む指定もあります。**HTMLファイルそのものがDBを検索するわけではありません。**

## 2. `main.rs`の基本構成

### 2.1 `use`と`mod`

```rust
use axum::{response::{Html, IntoResponse, Response}, routing::{get, post}, Json, Router};
use sqlx::{mysql::MySqlPoolOptions, MySqlPool};
mod production;
mod equipment;
mod master;
mod cost;
mod access_log;
mod unit_price;
mod production_excel;
mod product_cost;
```

これは関連部分の抜粋です。

- `use`：外部ライブラリやモジュールの型・関数を使えるようにする。
- `mod`：機能を別のRustモジュールに分ける宣言。
- `Router`：URLに応じて処理関数を選ぶAxumの仕組み。
- `Html`：HTMLレスポンスを表す型。

### 2.2 アプリ全体の状態 `AppState`

```rust
#[derive(Clone)]
struct AppState {
    pool: MySqlPool,
    sessions: Arc<Mutex<HashMap<String, Session>>>
}
struct Session {
    user_id: String,
    expires: Instant
}
```

| 記述 | 意味 |
|---|---|
| `MySqlPool` | MySQL接続を再利用するプール |
| `HashMap<String, Session>` | トークンをキーにセッション情報を管理 |
| `Arc` | 複数処理で同じデータを共有 |
| `Mutex` | 共有データへのアクセスを排他制御 |
| `#[derive(Clone)]` | `Clone`を自動実装 |

セッションはメモリ上に保存され、サーバーを再起動すると失われます。

## 3. サーバー起動の流れ

`main()`は次の形で宣言されています。

```rust
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // 実際には環境変数、ログ、DB、Router、待受の設定を実行
    Ok(())
}
```

- `#[tokio::main]`：非同期処理の実行環境を用意する。
- `async fn`：非同期関数。
- `Result`：成功・失敗を呼び出し元に伝える。
- `?`：失敗時にエラーを返す。

実際の起動順序：

1. `dotenvy::dotenv().ok()`で`.env`を読み込む。
2. アクセスログのディレクトリ、ファイル名、最大サイズ、保持世代を設定。
3. `tracing`によるコンソール・ファイルログを設定。
4. `DATABASE_URL`と`BIND_ADDRESS`を読み込む。
5. `validate_bind_address()`で待受先を検証。
6. MySQL接続プールを作成。
7. `Router`にURLとハンドラーを登録。
8. アクセスログのミドルウェアを組み込む。
9. TCP待受を開始し、Ctrl+Cでの停止を受け付ける。

`dotenvy::dotenv().ok()` は `.env` の読み込みエラーを無視します。すでに設定されている環境変数はそのまま使用され、最終的に必須の `DATABASE_URL` を取得できなければ、後続処理で起動に失敗します。

```rust
let pool = MySqlPoolOptions::new()
    .max_connections(5)
    .acquire_timeout(Duration::from_secs(5))
    .connect(&database_url).await?;
```

DB接続数の上限は**5**、接続取得待ちのタイムアウトは**5秒**です。

### 待受アドレス

既定値は`127.0.0.1:3000`です。LAN向けに待ち受けるには`ALLOW_INSECURE_LAN=1`と具体的なIPアドレス指定が必要です。`0.0.0.0`や`[::]`は拒否されます。

## 4. `main.rs`が`index.html`を配信する場所

```rust
.route("/", get(index))
.route("/login", get(index))
```

`/`または`/login`へのGETリクエストを`index()`に渡します。

```rust
async fn index() -> Html<&'static str> {
    Html(include_str!("../static/index.html"))
}
```

- `include_str!()`：指定ファイルの文字列を**コンパイル時に実行ファイルへ埋め込む**。
- `Html(...)`：ブラウザへHTMLとして返す。
- `&'static str`：プログラムの実行期間中、有効な文字列参照。

したがって、HTMLを変更した場合は、変更を反映するためにRustアプリの再ビルドとサーバーの再起動が必要です。CSS・JavaScriptも同様です。

## 5. `index.html`の先頭：ページ設定とファイル読込

```html
<!doctype html>
<html lang="ja">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width,initial-scale=1">
  <title>PCDT</title>
  <link rel="stylesheet" href="/app.css">
  <script src="/app.js" defer></script>
</head>
```

| 記述 | 役割 |
|---|---|
| `<!doctype html>` | HTML5として解釈させる |
| `lang="ja"` | 日本語ページであることを示す |
| `charset="utf-8"` | 文字コードを指定 |
| `viewport` | スマートフォンなどでの表示幅を調整 |
| `<title>` | ブラウザのタブ名 |
| `<link rel="stylesheet">` | CSSを読み込む |
| `<script ... defer>` | JSを読み込み、HTML解析後に実行する |

`main.rs`は`/app.css`と`/app.js`にもルートを定義しています。

```rust
.route("/app.css", get(css))
.route("/app.js", get(js))
```

対応するハンドラーは`include_str!("../static/app.css")`、`include_str!("../static/app.js")`で内容を返します。

## 6. `index.html`の画面全体

画面は大きく以下の領域で構成されています。

| HTMLのID | 内容 |
|---|---|
| `login-view` | ログイン画面 |
| `app-view` | ログイン後のアプリ画面 |
| `account` | ユーザー名とログアウトボタン |
| `menu` | メニュー表示領域 |
| `home-view` | ホーム画面 |
| `wp-view` | 装置マスタ |
| `role-view` | ロールマスタ |
| `user-view` | ユーザーマスタ |
| `menu-view` | メニューマスタ |
| `role-menu-view` | ロールメニュー設定 |
| `lead-list-view` | リードタイム一覧 |
| `lead-setting-view` | リードタイム設定 |
| `forecast-view` | Wafer投入数設定 |
| `recipe-view` | レシピ設定 |
| `cost-view` | コスト集計 |
| `unit-price-view` | 単価マスタ |
| `product-cost-view` | 機種コスト集計 |

多くの領域には`hidden`が付いており、初期状態では非表示です。実際の画面切替ロジックは`index.html`内には書かれていません。

## 7. ログイン画面のHTMLとRustの対応

HTMLには次の要素があります。

```html
<div id="login-view" class="login-view" hidden>
  <form id="login-form" class="login-form">
    <label>ユーザー ID
      <input name="user_id" autocomplete="username" required maxlength="128" autofocus>
    </label>
    <p id="login-error" class="error" role="alert"></p>
    <button type="submit">ログイン</button>
  </form>
</div>
```

`required`は必須入力、`maxlength="128"`は入力長の上限を指定します。HTMLの `maxlength` は UTF-16 のコード単位で数えます。一方、Rust側の `id.len()` は UTF-8 のバイト数を数えるため、日本語を含むIDは画面上で128文字未満でもサーバー側の128バイト制限により拒否される場合があります。`role="alert"`はエラー通知のアクセシビリティ用属性です。

Rust側には次のルートがあります。

```rust
.route("/api/login", post(login))
.route("/api/logout", post(logout))
.route("/api/session", get(session))
```

`login()`はDBに存在するユーザーIDとロールを確認し、ランダムなトークンを生成します。セッション有効期間は**8時間**、Cookie名は`pcdt_session`です。

**重要な注意：この実装はパスワードを検証しません。** ユーザーIDのみのログインは本人認証として使えないため、本番環境への公開には適切な認証方式への変更が必要です。

## 8. `index.html`のメニューと権限管理

```html
<nav id="menu" aria-label="メインメニュー"></nav>
```

HTMLにはメニューの表示先がありますが、メニュー項目を並べる処理は書かれていません。

Rust側の`identity()`はDBからユーザー情報とロールに対応するメニュー一覧を取得します。`authorize()`は次を確認します。

1. Cookieから有効なセッションを取得。
2. ユーザーに対象メニューの利用権限があるか確認。
3. 更新操作の場合は`save_authority_flag == 1`か確認。

通常、未ログイン時はHTTP **401**、権限不足時は**403**を返します。ただし、不正なJSONなどはハンドラーの権限確認より前にAxumの抽出処理が拒否し、別のステータスを返す場合があります。

メニューの表示はログイン時、またはページ再読み込み時に取得したユーザー・メニュー情報を基に作られます。一方、多くの業務APIは呼び出しのたびに `identity()` を通じてDBのロールとメニュー割り当てを取得します。そのため、ロールやメニューの割り当てを変更した後、画面のメニュー表示にも反映するにはページを再読み込みするか、再ログインします。

## 9. 単価マスタのHTML構造

`index.html`の該当箇所を整形した抜粋です。

```html
<div id="unit-price-view" hidden>
  <h1>単価マスタ</h1>
  <button type="button" id="unit-price-search">検索</button>
  <button type="button" id="unit-price-export" disabled>Excel 出力</button>
  <input type="file" id="unit-price-file"
         accept=".xlsx,application/vnd.openxmlformats-officedocument.spreadsheetml.sheet">
  <p id="unit-price-message" role="status" aria-live="polite"></p>
  <span id="unit-price-count"></span>
  <table class="numeric-unit-price">
    <thead>
      <tr><th>No.</th><th>部品コード</th><th>部品名</th>
          <th>単価</th><th>更新者</th><th>更新日</th></tr>
    </thead>
    <tbody id="unit-price-rows"></tbody>
  </table>
</div>
```

| 要素 | 役割 |
|---|---|
| `unit-price-view` | 単価マスタ画面全体 |
| `unit-price-search` | 検索ボタン |
| `unit-price-export` | Excel出力ボタン。初期状態は無効 |
| `unit-price-file` | Excelファイル選択欄 |
| `unit-price-message` | 状況・エラー表示欄 |
| `unit-price-count` | 検索件数表示欄 |
| `unit-price-rows` | 一覧表のデータ行を入れる空の領域 |

`<thead>`には見出しが固定で定義され、`<tbody>`は空です。実データの行はブラウザ側のスクリプトで追加される構造です。

`index.html`には「取込時は既存の単価データ全件がExcelの内容に置き換わる」という注意文もあります。

## 10. `main.rs`のAPIルーティング

`main.rs`では`.route()`によってURLを各機能のRustハンドラーへ割り当てています。

単価マスタに関する定義例：

```rust
.route("/api/unit-prices", get(unit_price::list))
.route("/api/unit-prices/excel", get(unit_price::export))
.route("/api/unit-prices/preview", post(unit_price::preview)
    .layer(axum::extract::DefaultBodyLimit::max(10 * 1024 * 1024 + 65536)))
.route("/api/unit-prices/import", post(unit_price::import)
    .layer(axum::extract::DefaultBodyLimit::max(10 * 1024 * 1024 + 65536)))
```

| URL | HTTPメソッド | `main.rs`での接続先 |
|---|---|---|
| `/api/unit-prices` | GET | `unit_price::list` |
| `/api/unit-prices/excel` | GET | `unit_price::export` |
| `/api/unit-prices/preview` | POST | `unit_price::preview` |
| `/api/unit-prices/import` | POST | `unit_price::import` |

ここでは**URLと関数の対応だけ**を扱います。各関数の内部実装は本書の対象外です。

## 11. `index.html`で読み込むJavaScriptと`main.rs`の配信

HTML末尾には以下があります。

```html
<script src="/production.js" defer></script>
<script src="/equipment.js" defer></script>
<script src="/cost.js" defer></script>
<script src="/unit-price.js" defer></script>
<script src="/product-cost.js" defer></script>
```

`main.rs`はこれらのURLに対するGETハンドラーを持ち、`include_str!()`で各ファイルを返します。

```rust
async fn unit_price_js() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
     include_str!("../static/unit-price.js"))
}
```

**整理すると：** `index.html`は「どのJSを読み込むか」を指定し、`main.rs`は「そのURLで何を返すか」を指定します。

## 12. アクセスログと画面遷移ログ

```rust
.layer(middleware::from_fn_with_state(state, log_access))
```

`log_access()`はリクエストID、クライアントIP、ユーザーID、画面名、HTTPメソッド、ルート、ステータスコード、処理時間を記録します。画面名は主に `/api/page-view` の通知に付与され、ログインAPIは「ログイン」、画面名が付与されない通常のAPIリクエストなどは `—` と記録されます。

`POST /api/page-view`はSPAの画面切替を記録し、`paymentucplusmaster`は「単価マスタ」として扱われます。通知はブラウザーから送信されるため、送信失敗や偽装の可能性があります。ログにはマッチしたルート名を使用し、URL内の個別値を記録しない設計です。

アクセスログの日時とローテーション後のファイル名の日時はUTCです。日本時間はUTCより9時間進んでいます。サーバーの起動とCtrl+Cによる通常停止もログに記録しますが、強制終了や停電などでは停止ログを残せない場合があります。

## 13. `main.rs`にあるテスト

`#[cfg(test)]`内には次のテストが含まれます。

- アクセスログにIP・ルート・HTTPステータスが記録されること。
- URL中の個別値やセッショントークンがログに出ないこと。
- LAN待受に明示設定が必要なこと。
- 開発DBを使ったログイン、ログアウト、権限確認、メニュー管理など。

開発DBが必要な一部テストは`#[ignore]`により通常実行されません。

## 14. 保守・改修時の確認先

| 変更内容 | 確認する場所 |
|---|---|
| ページタイトル、見出し、ボタン名 | `index.html` |
| 表の列見出しや入力欄 | `index.html` |
| JSやCSSの読み込み先 | `index.html`と`main.rs`の配信ルート |
| URLとRust関数の対応 | `main.rs`の`.route()` |
| DB接続設定 | `main.rs`の`DATABASE_URL`と`MySqlPoolOptions` |
| ログイン・権限 | `main.rs`の`login()`、`session_user()`、`authorize()` |
| アクセスログ | `main.rs`の`log_access()`とログ設定 |
| 画面表示・非表示の実際の切替 | HTMLには`hidden`があるが、切替コードは別ファイルのため本書の対象外 |

### 特に重要な注意

1. **認証**：ユーザーIDだけでログインできる設計は、本人確認が必要な本番利用に適しません。
2. **LAN公開**：`ALLOW_INSECURE_LAN=1`は安全な認証を追加する設定ではありません。
3. **Cookie**：現行のCookieには`HttpOnly`と`SameSite=Strict`がありますが、`Secure`属性は指定されていません。HTTPS運用時は設定を見直してください。
4. **セッション**：メモリ保存なので再起動で消えます。
5. **再ビルド・再起動**：`include_str!()`でHTML・JS・CSSを組み込むため、変更後は再ビルドしてサーバーを再起動する必要があります。

## 15. 文法早見表

| 記述 | 言語 | 意味 |
|---|---|---|
| `use` | Rust | 他モジュールの型・関数を利用 |
| `mod` | Rust | モジュールを宣言 |
| `struct` | Rust | データ構造を定義 |
| `Arc<Mutex<T>>` | Rust | 共有状態と排他制御 |
| `async fn` / `.await` | Rust | 非同期処理 |
| `Result<T,E>` / `?` | Rust | 成功・失敗とエラー伝播 |
| `.route()` | Rust | URLと処理関数の対応 |
| `include_str!()` | Rust | ファイルをコンパイル時に埋め込む |
| `<div>` | HTML | 画面領域をまとめる |
| `<form>` | HTML | 入力フォーム |
| `<button>` | HTML | 操作ボタン |
| `<table>` / `<thead>` / `<tbody>` | HTML | 一覧表の構造 |
| `id="..."` | HTML | 要素を識別する名前 |
| `hidden` | HTML | 要素を非表示にする |
| `<script src="..." defer>` | HTML | JSの読み込みと遅延実行 |

## まとめ

- **`main.rs`**：Webサーバーを起動し、HTML/CSS/JSを配信し、APIと認証・ログを管理する。
- **`index.html`**：ログイン画面や単価マスタを含む各画面の構造を定義する。
- **両者の接点**：`main.rs`の`index()`が`index.html`を返し、HTMLに書かれた`/app.css`や`/app.js`などの要求にも`main.rs`が応答する。

---

*出典：ユーザー提供の`main.rs`、`index.html`。他ファイルの実装内容は対象外です。*
