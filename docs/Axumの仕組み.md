# Rust PCDT の Axum の仕組み

| 項目 | 内容 |
|---|---|
| 対象 | Rust PCDT 0.1.0 の現行実装 |
| 作成日 | 2026-12-17 |
| 対象読者 | このアプリの仕組みを理解し、保守する開発者 |
| 関連資料 | [技術仕様書](技術仕様書.md)、[README](../README.md) |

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
