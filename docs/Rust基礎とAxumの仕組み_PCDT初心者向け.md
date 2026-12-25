# Rust PCDT 開発者のための Rust基礎とAxumの仕組み

| 項目 | 内容 |
|---|---|
| 対象 | Rust PCDT 0.1.0（元資料の記述に基づく） |
| 対象読者 | Rust初心者・Axumを初めて使う保守開発者 |
| 学習目標 | AI生成コードを読み、データの流れと変更箇所を説明し、安全に改修する |
| 関連資料 | [技術仕様書](技術仕様書.md)、[README](../README.md) |

> **確認範囲**：PCDT固有の記述は元の「Axumの仕組み.md」に基づく。`main.rs` 等の実ソース照合は未実施。以下の「学習用コード」はPCDTの実装とは区別する。

## 学習の道筋

1. **第1部 Rustの基礎**：構文・型・所有権・エラー処理・非同期を、PCDTの処理と結び付けて理解する。
2. **第2部 Axumの仕組み**：HTTPからDB、JSON、画面までの往復と、保守時の判断を理解する。
3. 最後に、`GET /api/wp` の呼び出し経路をソース上で自力で追う。

---

# 第1部 Rustの基礎：PCDTのコードを読むために

## 1-1. Rustプログラムの見方

```rust
use std::collections::HashMap;

fn main() {
    let mut counts: HashMap<String, u32> = HashMap::new();
    counts.insert("WP".to_string(), 1);
    println!("{:?}", counts);
}
```

| 記述 | 意味 |
|---|---|
| `use` | 型や関数を短い名前で参照できるようにする |
| `fn main()` | プログラムの開始関数 |
| `let` | 変数を宣言する。標準では変更不可 |
| `mut` | 変数の値の変更を許す |
| `HashMap<String, u32>` | 文字列キーと32ビット符号なし整数値の対応表 |
| `::` | モジュールや型に属する項目へのパス |
| `!` | `println!` のようなマクロ呼び出し |
| `;` | 文の終わり。末尾の式はセミコロンを省略すると戻り値になり得る |

PCDTでは `use axum::...` がHTTP関連、`use sqlx::...` がDB関連の型を取り込む。`mod equipment;` は別モジュールを宣言し、`equipment::list_wp` はその中の関数を指す。**`mod` はモジュール定義、`use` は名前を利用しやすくする宣言**である。

## 1-2. 関数と型：戻り値を読む

```rust
fn normalize_offset(offset: Option<u32>) -> u32 {
    offset.unwrap_or(0)
}
```

- `offset: Option<u32>` は「指定されない場合もある整数」を受け取る。
- `-> u32` は戻り値の型。
- `unwrap_or(0)` は `None` の場合に0を使う。`unwrap()` のように `None` でパニックしない。
- PCDTの検索条件やページングのように、値が省略され得るAPIで重要。

## 1-3. 条件分岐・繰り返し・match

```rust
fn label(flag: Option<u8>) -> &'static str {
    match flag {
        Some(1) => "使用中",
        Some(0) => "未使用",
        _ => "指定なし",
    }
}
```

`match` は列挙されたパターンを調べる。`_` は残りすべて。`if` は真偽条件、`for item in items` は各要素の処理に使う。`Option` と `Result` はRustの `enum`（列挙型）であり、例外的な状態を型で表す。

## 1-4. 構造体とSerde：APIデータの形を決める

```rust
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
struct WpFilterExample {
    use_flag: Option<String>,
    offset: Option<u32>,
}

#[derive(Serialize)]
struct WpRowExample {
    id: u32,
    name: String,
}
```

- `struct` は名前付きフィールドの集まり。
- `Deserialize` はHTTPクエリやJSONをRustの構造体へ読み込む際に利用する。
- `Serialize` は構造体をJSONなどへ書き出す際に利用する。
- `String` は所有する文字列、`&str` は借用する文字列スライス。
- 上記は**学習用の型名**。実際のPCDTでは `WpFilter` 等の定義をソースで確認する。

## 1-5. 所有権と借用：なぜ `&pool` と書くのか

```rust
fn count_chars(text: &str) -> usize {
    text.chars().count()
}

fn main() {
    let name = String::from("PCDT");
    let n = count_chars(&name);
    println!("{}: {}", name, n);
}
```

`&name` は文字列の所有権を渡さず一時的に借りる。だから関数呼び出し後も `name` を使える。`&mut T` は変更可能な借用だが、同時アクセスには制約がある。`Clone` は複製で、型によりコストが違う。SQLxのプールは共有ハンドルを複製できるため、各リクエストで新しいプールを作る必要はない。

## 1-6. Result、`?`、エラーの伝播

```rust
fn parse_id(raw: &str) -> Result<u32, std::num::ParseIntError> {
    let id = raw.parse::<u32>()?;
    Ok(id)
}
```

1. `parse` が成功すると `Ok(id)`。
2. 失敗すると `Err(ParseIntError)`。
3. `?` は成功値を取り出し、失敗なら呼び出し元へ早期にエラーを返す。
4. HTTPハンドラーでは、このエラーを適切なステータス・応答に変換する設計が必要。

`unwrap()` は失敗時にパニックするため、利用者の入力やDB障害の通常処理には安易に使わない。

## 1-7. async / awaitとTokio

```rust
#[tokio::main]
async fn main() {
    // Tokioが非同期タスクを実行する基盤を用意する
}
```

`async fn` は非同期関数を定義する。`.await` は非同期処理の完了を待ち、その間にランタイムが別のタスクを実行できる。ただし、CPU負荷の高い同期処理やブロッキングI/Oを非同期タスクで直接長時間実行すると、他のリクエストを妨げる場合がある。AxumはHTTP処理、Tokioは実行基盤、SQLxは非同期DBアクセスを担当する。

## 1-8. Cargoとモジュール：保守時に使うコマンド

| 対象 | 役割 |
|---|---|
| `Cargo.toml` | パッケージ情報と依存ライブラリの指定 |
| `Cargo.lock` | 解決された依存バージョンの記録 |
| `src/main.rs` | バイナリアプリの入口とRouter等 |
| `src/equipment.rs` | PCDTの装置関連処理（元資料に基づく） |
| `cargo fmt --check` | フォーマット差分の確認 |
| `cargo check` | 実行ファイル生成を省いて型チェック |
| `cargo test` | テスト実行。DB接続先・テストの副作用は事前確認 |

### 第1部の学習確認

- `Option<T>` と `Result<T,E>` の違いを説明できるか。
- `&pool` と `pool.clone()` の意味を区別できるか。
- `async fn` と `.await` の役割を説明できるか。
- `mod equipment;` と `equipment::list_wp` の関係を説明できるか。

参考：[The Rust Programming Language](https://doc.rust-lang.org/book/) 第3～7章、第9～11章、第17章。

---

# 第2部 Axumの仕組み：PCDTでHTTPを処理する

**最初に覚える処理の流れ**：ブラウザー → Router → Handler → SQLx → MySQL → JSON → JavaScript。

| 用語 | 役割 | PCDTの例 |
|---|---|---|
| Router | URLとHTTPメソッドを関数に対応付ける | `GET /api/wp` → `equipment::list_wp` |
| Handler | リクエストを処理する関数 | 装置検索 |
| Extractor | HTTP情報をRustの型へ取り出す | `Query<WpFilter>` |
| State | DBプール等の共有状態を渡す | `AppState` |
| Response | HTTP応答へ変換する | `Json(...)` |

## 1. Axum の役割

Axum は Rust 製の Web アプリケーション用フレームワークである。ブラウザーからの HTTP リクエストを受け取り、URL と HTTP メソッドに対応する処理を呼び出し、結果を HTTP レスポンスとして返す。

このアプリでは Axum が HTML・CSS・JavaScript の配信と JSON API を担当する。画面自体は HTML / CSS / JavaScript で作り、ブラウザーが JavaScript の `fetch` で API を呼び出す。MySQL へのアクセスには SQLx を使う。Axum が直接画面を描画したり SQL を実行したりするわけではない。

```mermaid
flowchart LR
    User[利用者] --> Browser[ブラウザー<br/>HTML / CSS / JavaScript]
    Browser -->|HTTP リクエスト| Axum[Axum<br/>ルーティングと API]
    Axum -->|HTML / CSS / JS または JSON| Browser
    Axum -->|SQLx| DB[(MySQL)]
    Axum --> Session[サーバーメモリ内のセッション]
    Axum --> Log[アクセスログ / SQL ログ]
```

| 技術 | 役割 |
|---|---|
| Axum 0.8 | URL と処理の対応付け、リクエストの受け取り、レスポンスの返却 |
| Tokio 1 | ネットワーク通信や DB アクセスなどの非同期処理の実行 |
| SQLx 0.8 | MySQL 接続プール、SQL の実行、結果の Rust 構造体への変換 |
| Serde | JSON やクエリ文字列と Rust 構造体の相互変換 |
| tracing | アクセス、SQL 実行、エラーなどのログ記録 |

バージョン指定は [Cargo.toml](../Cargo.toml)、実際に解決されたバージョンは `Cargo.lock` を参照する。

## 2. 起動の流れ

起動処理は [src/main.rs](../src/main.rs) の `main` にある。

1. `.env` と環境変数から設定を読み込み、ログ出力を初期化する。
2. `DATABASE_URL` と待受アドレスを読み、LAN 待受の場合は許可設定を確認する。
3. SQLx で MySQL に接続し、接続プールを作成する。接続できなければ起動を中止する。
4. DB 接続プールとセッションを保持する `AppState` を作成する。
5. `Router` に URL、HTTP メソッド、処理関数を登録し、ログ用ミドルウェアを設定する。
6. TCP ポートで待ち受け、`axum::serve` で HTTP リクエストを受け付ける。Ctrl+C で正常終了する。

`#[tokio::main]` は Tokio の非同期実行環境を用意する。DB 接続などの `async` 処理は `.await` を使って完了を待つ。DB 接続プールは最大 5 接続、取得タイムアウトは 5 秒である。

## 3. 画面が表示されるまで

1. ブラウザーが `GET /` を送る。
2. Axum が `index` 関数を呼び出し、HTML を返す。`GET /login` も同じ HTML を返す。
3. HTML の指定に従い、ブラウザーが CSS と JavaScript を取得する。
4. JavaScript が `/api/session` に問い合わせ、ログイン画面またはアプリ画面を表示する。
5. メニュー選択時は HTML 内の表示領域を切り替え、必要な API を呼び出して結果を表示する。画面表示をログに記録するため `/api/page-view` にも通知する。

| ファイル | 内容 |
|---|---|
| [static/index.html](../static/index.html) | ログイン、ホーム、各業務画面の HTML |
| [static/app.css](../static/app.css) | 色、レイアウトなどの見た目 |
| [static/app.js](../static/app.js) | ログイン、メニュー、ホーム、マスタ管理、装置一覧 |
| [static/equipment.js](../static/equipment.js) | 装置詳細・一括編集、レシピ設定 |
| [static/production.js](../static/production.js) | リードタイム、Wafer 投入数設定 |
| [static/cost.js](../static/cost.js) | コスト集計画面 |

画面は JavaScript で切り替える構成であり、画面ごとに Axum が別の HTML を生成する仕組みではない。HTML などは `include_str!` によってビルド時に実行ファイルへ組み込まれるため、変更後は再ビルドと再起動が必要である。ブラウザー側に古いファイルが残る場合は再読み込みする。

## 4. ルーティング

ルーティングとは、受信した URL と HTTP メソッドから実行する関数を選ぶ仕組みである。定義は `main.rs` の `Router::new()` 以降にある。

```rust
// 実際のルート定義から抜粋
.route("/api/login", post(login))
.route("/api/wp", get(equipment::list_wp))
.route("/api/equipment/{id}", get(equipment::wp_detail).put(equipment::save_wp))
```

| 例 | 実行される処理 |
|---|---|
| `POST /api/login` | ログイン |
| `GET /api/session` | ログイン状態とメニューの取得 |
| `GET /api/wp` | 装置マスタ一覧の検索 |
| `GET /api/equipment/装置ID` | 指定装置の詳細取得 |
| `PUT /api/equipment/装置ID` | 指定装置の更新 |
| `POST /api/page-view` | 画面表示のログ通知 |

`{id}` は URL に含まれる値を表し、ハンドラーでは `Path<String>` として受け取る。URL 一覧の詳細は [技術仕様書](技術仕様書.md) の API 一覧を参照する。

## 5. ハンドラーとデータの受け渡し

ハンドラーはルートに登録された Rust の関数である。Axum は引数の型に応じてリクエストから必要な情報を取り出す。この取り出しを「抽出」と呼ぶ。

| 型 | 受け取るもの | 例 |
|---|---|---|
| `State<AppState>` | アプリ共通の DB 接続プールやセッション | DB を使用する API |
| `HeaderMap` | HTTP ヘッダー | Cookie によるセッション確認 |
| `Path<String>` | URL のパスに含まれる値 | 装置 ID |
| `Query<WpFilter>` | URL の `?` 以降の検索条件 | 工場ライン、工程、使用フラグ |
| `Json<Login>` | JSON 形式のリクエスト本文 | ログイン時のユーザー ID |

`Query` や `Json` では、Serde が受信データを構造体に変換する。形式が不正な場合は、ハンドラーの処理が始まる前に Axum がエラー応答を返すことがある。レスポンスでは `Json(...)` を使って構造体を JSON に変換する。`Result` の成功時はデータやステータス、エラー時はステータスとメッセージを返す。

## 6. 装置マスタ検索の例

```mermaid
sequenceDiagram
    actor U as 利用者
    participant B as ブラウザー / JavaScript
    participant A as Axum
    participant D as MySQL
    U->>B: 検索条件を選択して検索
    B->>A: GET /api/wp?use_flag=1&offset=0
    A->>A: ログ用ミドルウェア・検索条件の抽出
    A->>A: セッション確認
    A->>D: ユーザーとメニュー権限を確認
    A->>D: 条件を指定して装置を検索
    D-->>A: 検索結果
    A-->>B: JSON（items、has_more）
    B-->>U: 一覧を表示
```

検索画面は `static/index.html`、送信と表示は `static/app.js` の `search`、サーバー側の検索処理は `src/equipment.rs` の `list_wp` にある。

- JavaScript は選択した検索条件と表示開始位置 `offset` を送る。未選択の条件は送らない。
- `WpFilter` で条件を受け取り、使用フラグの空文字は条件なし、`0` は未使用、`1` は使用として扱う。
- 有効なセッションと装置マスタのメニュー権限を確認する。
- SQLx の `QueryBuilder` で指定された条件のみ SQL に加え、値はバインドする。
- 最大 101 件を取得し、画面には最大 100 件を返す。101 件目の有無を `has_more` に設定する。

## 7. ログインと権限

ログイン API は受信したユーザー ID を DB のユーザー・ロールと照合する。該当ユーザーが存在する場合、ランダムなセッショントークンを発行し、`pcdt_session` Cookie に設定する。セッション本体はサーバーのメモリ内に保持し、有効期間は 8 時間である。サーバー再起動時は失われ、再ログインが必要になる。

業務 API は Cookie からセッションを確認し、DB から取得したロール別メニューに対象画面があるかを確認する。更新 API は保存権限も確認する。未ログインは原則 `401`、権限不足は `403` を返す。

**現状はパスワードを検証しないため、ユーザー ID の入力は本人認証ではない。** 社内テスト向けの実装であり、継続運用には本人認証や通信保護などの設計が必要である。

## 8. ミドルウェアとログ

ミドルウェアは、ハンドラーの前後に共通処理を挟む仕組みである。このアプリの `log_access` はリクエストをハンドラーに渡し、応答後に接続元 IP、ユーザー、画面名、メソッド、ルート、ステータス、処理時間を記録する。画面名は主に `/api/page-view` の通知で記録され、すべての API リクエストに画面名が付くわけではない。

SQLx の SQL と DB エラーもファイルに出力し、リクエスト ID で関連付ける。SQL のバインド値、URL のクエリ値、本文、Cookie はアクセスログに記録しない。SQL エラー等に情報が含まれる可能性があるためログの閲覧権限に注意する。ログ名・サイズ・保持数は環境変数で設定できる。詳細は [README](../README.md) のアクセスログを参照する。

## 9. 機能追加・変更時に確認する場所

| 変更したい内容 | 主な変更箇所 |
|---|---|
| 画面の項目・配置 | `static/index.html`、`static/app.css` |
| ボタン操作・検索結果の表示 | 対象画面の `static/*.js` |
| API の URL・メソッド | `src/main.rs` のルート定義 |
| 検索・更新や入力確認 | `src/equipment.rs`、`src/production.rs`、`src/master.rs`、`src/cost.rs` の対象関数 |
| 画面表示ログ | `src/main.rs` の `page_view` の許可リスト、および画面を開く JavaScript |
| 権限 | API 側の権限確認と DB のメニュー・ロール設定 |

変更時は画面表示だけでなく、API 側でも入力と権限を検証する。Rust の通常テストは `cargo test` で実行する。開発用 MySQL が必要なテストは通常のテスト実行では除外されるため、必要に応じて対象環境で個別に実行する。


---

## 補講A. 最小サンプルで通信の仕組みを追う

以下は**学習用の独立した例**であり、PCDTの実コードではない。Axum 0.8系の書き方を想定する。

```rust
use axum::{extract::{Path, Query}, routing::get, Json, Router};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
struct Filter { active: Option<bool> }

#[derive(Serialize)]
struct Item { id: u32, name: String, active: bool }

async fn get_item(
    Path(id): Path<u32>,
    Query(filter): Query<Filter>,
) -> Json<Item> {
    let active = filter.active.unwrap_or(true);
    Json(Item { id, name: "サンプル".to_string(), active })
}

#[tokio::main]
async fn main() {
    let app = Router::new().route("/api/items/{id}", get(get_item));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000")
        .await
        .expect("ポートを開けません");
    axum::serve(listener, app).await.expect("サーバー異常終了");
}
```

`Cargo.toml` には互換性のある `axum`、`tokio`（`full` または必要な機能）、`serde`（`derive` 機能）を指定する。実際のPCDTでは既存の `Cargo.toml` と `Cargo.lock` を優先する。

**実行時の流れ**

1. ブラウザーやJavaScriptが `GET http://127.0.0.1:3000/api/items/12?active=false` を送る。
2. Routerが `/api/items/{id}` と `GET` に一致するハンドラー `get_item` を選ぶ。
3. `Path<u32>` が `12` を数値として取り出す。
4. `Query<Filter>` が `active=false` を `Some(false)` として取り出す。
5. 関数が `Item` を作り、`Json(Item)` を返す。
6. AxumがJSON形式のHTTPレスポンスに変換する。JavaScriptは `response.json()` で受け取れる。

```json
{"id":12,"name":"サンプル","active":false}
```

`/api/items/abc` のように `u32` へ変換できないパス値は、通常ハンドラー実行前に拒否される。リクエスト本文のJSON抽出でも、不正な形式や型不一致はハンドラー前のエラーになり得る。

### 11.1 JavaScriptとの境界

```javascript
const response = await fetch('/api/items/12?active=false');
if (!response.ok) {
  throw new Error(`HTTP ${response.status}`);
}
const item = await response.json();
console.log(item.name);
```

ここでの `await` はJavaScript側の非同期処理。Rustの `.await` とは言語が異なるが、「結果を待ちながら他の処理を妨げにくい」という発想は共通する。**RustがHTMLに変換されるわけではない**。Rustはサーバーで実行され、JSONを送り、ブラウザーのJavaScriptがDOMを更新する。

## 補講B. `State` とDB接続プールの共有

PCDTでは起動時に接続プールを作り、`AppState` を通じてハンドラーから利用する。以下は概念例。

```rust
use axum::{extract::State, routing::get, Router};
use sqlx::MySqlPool;

#[derive(Clone)]
struct AppState { pool: MySqlPool }

async fn health(State(state): State<AppState>) -> String {
    format!("DBプールの接続数: {}", state.pool.size())
}

fn routes(state: AppState) -> Router {
    Router::new().route("/health", get(health)).with_state(state)
}
```

- `with_state(state)` はRouterに共有状態を渡す。
- `State(state): State<AppState>` はハンドラーでその状態を受け取る。
- `MySqlPool` のクローンはプールの共有ハンドルを複製するもので、接続を毎回5本新設する意味ではない。
- DBの問い合わせでは `.await` を使う。**トランザクションが必要な複数更新は、途中失敗時にロールバックされるよう設計する**。
- DB接続情報をソースに直書きせず、環境変数などで管理し、ログにも出さない。

## 補講C. エラー処理とHTTPステータスを区別する

| 状況 | 代表的なHTTPステータス | 見るべき箇所 |
|---|---:|---|
| 正常に取得 | 200 | Handlerの戻り値、JSON |
| 入力形式が不正 | 400 / 422 など | Extractorの拒否、入力検証 |
| 未ログイン | 401 | セッション確認 |
| 権限不足 | 403 | ロール・保存権限 |
| URLが見つからない | 404 | Routerのパス定義 |
| HTTPメソッドが違う | 405 | `get` / `post` / `put` |
| サーバー内部・DB処理失敗 | 500 など | Handler、SQLx、ログ |

**注意**：実際のステータスはExtractorやアプリのエラー変換実装に依存する。DBで0件だった場合も、検索APIなら正常な空配列 `200` とする設計があり得る。エラーをすべて `500` にせず、入力不備・認証・権限・内部障害を区別する。

`Result<impl IntoResponse, AppError>` のような戻り値を用い、`AppError` に `IntoResponse` を実装すれば、内部エラーを適切なHTTPレスポンスへ変換できる。DBの生のエラーメッセージやSQL、接続情報を利用者へ返さない。

## 補講D. 初心者が混同しやすいポイント

| 誤解 | 正しい理解 |
|---|---|
| Axumが画面を作っている | このPCDTではHTML/JSが画面を構成し、Axumは配信とAPIを担当する |
| `.await` はサーバー全体を止める | その非同期処理の結果を待ち、実行基盤は他のタスクを進められる |
| `Json<T>` と `serde_json::Value` は同じ | `Json<T>` はHTTPのJSON入出力用ラッパー、`Value` は汎用JSON値 |
| `State` を使うとグローバル変数になる | Routerから管理された状態をハンドラーへ渡す仕組み |
| `GET` と `POST` はURLだけで決まる | 同じURLでもHTTPメソッドにより別のハンドラーを割り当てられる |
| 画面でボタンを隠せば更新できない | APIを直接呼べるため、サーバー側の権限確認が必須 |
| `include_str!` のファイルは実行時に読み直される | ビルド時に埋め込むので、ファイル変更後は再ビルドが必要 |

## 補講E. PCDTを安全に改修するための実践手順

例：装置一覧に新しい検索条件を追加する場合。

1. **画面を探す**：`static/index.html` に検索項目を追加する。
2. **送信処理を探す**：`static/app.js` の `search` でクエリ文字列に条件を追加する。URLエンコードを確認する。
3. **ルートを確認**：`main.rs` で `GET /api/wp` が `equipment::list_wp` に対応することを確認する。既存URLならルート追加は不要。
4. **Rustの受け取り型を確認**：`src/equipment.rs` の `WpFilter` に条件を追加する。省略可能なら `Option<T>` を検討する。
5. **SQLを変更**：`QueryBuilder` に条件を追加し、値はバインドする。文字列連結でユーザー入力をSQLに埋め込まない。
6. **認証・権限を維持**：検索処理に既存のセッション・メニュー権限確認が残っていることを確認する。
7. **動作確認**：条件なし、条件あり、空結果、無効な値、未ログイン、権限不足、100件超を試す。
8. **ビルド・テスト**：`cargo fmt --check`、`cargo check`、`cargo test` を使う。DB依存テストは接続先を明示してから実行する。
9. **ログを確認**：HTTPステータス、処理時間、SQLエラーを確認し、秘密情報が出力されていないか見る。

### 障害発生時の切り分け順

- **画面が出ない**：ブラウザーの開発者ツールのNetworkで `/`、CSS、JSの取得状況を確認。
- **ボタンを押しても反応しない**：ConsoleのJavaScriptエラーとイベント登録を確認。
- **APIが404/405**：URL、HTTPメソッド、Router定義を照合。
- **APIが401/403**：Cookie、セッション、メニュー権限を確認。
- **APIが500**：サーバーログとSQLxエラーを確認。接続先DBとスキーマを確認。
- **結果が古い**：ブラウザーキャッシュ、組み込み静的ファイルの再ビルド、DB検索条件を確認。

## 補講F. セキュリティと運用で必ず確認すること

現行資料の記述では、**ユーザーIDだけでログインでき、パスワードを検証していない**。これは本人認証ではないため、本番利用や社内LAN公開の前に認証方式を再設計する必要がある。

- Cookieには適切な `HttpOnly`、`Secure`（HTTPS利用時）、`SameSite` を検討し、セッション固定・CSRF対策も設計する。
- 社内LANでもHTTPS、ネットワーク制限、認証・認可、DB権限の最小化を検討する。
- 画面側の入力チェックだけに依存せず、サーバーで値の型、長さ、範囲、権限を検証する。
- ログにトークン、Cookie、パスワード、DB接続文字列を出さない。
- サーバーメモリ内セッションは再起動で失われ、複数サーバー構成では共有できない。必要なら共有セッションストア等を検討する。
- `0.0.0.0` で待ち受けると外部インターフェースにも公開され得る。学習時は `127.0.0.1` を基本にする。

## 補講G. 理解度チェック

1. `GET /api/wp` がどのRust関数を呼ぶか、どこを見れば分かるか？
2. `Query<WpFilter>` は何をどの型に変換するか？
3. DB検索が失敗したとき、ブラウザーには何を返すべきか？
4. `State` にDBプールを置く理由は何か？
5. HTMLだけを変更しても、なぜ再ビルドが必要な場合があるか？
6. ボタンを非表示にしても、API側の権限確認が必要なのはなぜか？

**答えの要点**：1. `main.rs` のRouter定義。2. URLのクエリをSerde経由でRust構造体へ。3. 内部情報を漏らさない適切なステータスとエラー応答。4. 接続プールを安全に共有するため。5. `include_str!` でビルド時に組み込まれるため。6. APIを直接呼び出せるため。

## 補講H. 参照資料と確認範囲

- [Axum公式ドキュメント](https://docs.rs/axum/latest/axum/)：Router、Handler、Extractor、State、Response、Middleware。
- [Tokio公式ドキュメント](https://docs.rs/tokio/latest/tokio/)：非同期実行環境。
- [SQLx公式ドキュメント](https://docs.rs/sqlx/latest/sqlx/)：DB接続プールとクエリ。
- [Serde公式ドキュメント](https://serde.rs/)：シリアライズとデシリアライズ。

**確認範囲**：第2部の1～9章にあるPCDT固有の挙動は、元の説明書に記載された内容を引き継いだもの。今回は `main.rs`、各モジュール、`Cargo.toml` の実ファイルとの突き合わせは行っていない。補講のコードは概念を学ぶための例であり、PCDTへの貼り付けを前提としない。実際の修正時はソースとバージョンを確認する。

