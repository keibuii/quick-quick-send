# Quy ước Code

> Áp dụng cho toàn bộ repo. CI kiểm tra tự động những gì có thể; phần còn lại kiểm tra khi review.

## 1. Chung

* **Ngôn ngữ:** code, tên định danh, comment trong code, commit message bằng **tiếng Anh**. Tài liệu trong `docs/` và chuỗi UI bằng **tiếng Việt** (UI đi qua i18n).
* **Định dạng:** UTF-8, LF, thụt lề theo `.editorconfig` (Rust 4 space, TS / JSON / YAML / MD 2 space), dòng cuối file có newline.
* **Comment:** giải thích *vì sao*, không lặp lại *cái gì*. Mọi chỗ cố ý lệch khỏi đặc tả phải có comment + link tài liệu.
* **TODO:** `TODO(<github-user>): <việc> (#issue)` — không để TODO không có issue khi merge vào `main`.
* **Không** commit code chết, code bị comment-out, `console.log` / `dbg!` debug.
* **Hằng số giới hạn** (kích thước, timeout, quota) không hard-code: đọc từ config (relay) hoặc từ `limits` của server (web).

### Đặt tên
* Tên nói lên ý định, không viết tắt khó hiểu (`per_receiver_queue`, không `prq`); tên ngắn một chữ cái chỉ dùng cho biến lặp / closure vài dòng.
* Hàm là **động từ** (`create_room`, `enter_room`, `flush`); kiểu và biến là **danh từ** (`RoomSettings`, `host_token`).
* Hàm / biến kiểu bool đọc như câu hỏi: `is_closed`, `has_host`, `allows(origin)`, `matches(token)`.
* Đơn vị nằm trong tên hoặc trong kiểu: `lag_timeout_ms: u64` hoặc `lag_timeout: Duration`, không `lag_timeout: u64`.

### Kích thước
| Đơn vị | Giới hạn | Ghi chú |
| :--- | :--- | :--- |
| File | ≤ ~400 dòng (kể cả test) | Quá thì tách theo trách nhiệm (vd `config/{env,units,validate}.rs`) |
| Hàm | ≤ ~50 dòng (không tính test) | Quá thì tách thành hàm con đặt tên theo từng bước (vd `session::run` → `handshake`, `enter_room`, `forward`). Ngoại lệ: bảng khai báo dài (danh sách route, `match` ánh xạ 1-1) |
| Dòng | 100 ký tự | Theo mặc định của `rustfmt` / Prettier `printWidth: 100` |
| Lồng khối | ≤ 3 cấp | Dùng `let ... else`, return sớm thay vì `if` lồng nhau |

Áp dụng cho code mới và code đang sửa; code cũ vượt giới hạn được tách khi có thay đổi chạm tới nó.

## 2. Rust (`crates/`)

### Công cụ
* Toolchain cố định trong `rust-toolchain.toml` (stable), **edition 2024**.
* `cargo fmt --check` và `cargo clippy --all-targets -- -D warnings` phải sạch.
* `cargo deny check` và `cargo audit` trong CI.

### Phong cách
* Đặt tên theo chuẩn Rust: `snake_case` cho hàm / biến / module, `PascalCase` cho type / trait, `SCREAMING_SNAKE_CASE` cho hằng.
* `#![forbid(unsafe_code)]` ở mọi crate (trừ khi có ADR cho phép).
* **Lỗi:** crate thư viện (`qqs-protocol`) dùng `thiserror` với enum lỗi cụ thể; binary (`qqs-relay`, `qqs-loadtest`) được dùng `anyhow` ở tầng ngoài cùng (`main`, khởi tạo). Ngoại lệ: thư viện của `qqs-loadtest` là công cụ kiểm thử, lỗi chỉ để báo người chạy test, nên dùng `anyhow`.
* **Không `unwrap()` / `expect()`** ngoài test và ngoài chỗ bất biến được chứng minh (khi đó `expect("lý do bất biến")`).
* **Async:**
  * Không giữ guard (`DashMap`, `Mutex`) qua `.await`.
  * Không I/O blocking trong task async; dùng `spawn_blocking` khi bắt buộc.
  * Room actor không `await` I/O mạng; chỉ gửi vào hàng đợi.
  * Mọi channel phải **bounded**; ghi rõ chính sách khi đầy.
* **Bộ nhớ:** dùng `bytes::Bytes` cho payload; không `clone()` dữ liệu chunk (chỉ clone `Bytes`).
* **Log:** `tracing` với field có cấu trúc (`info!(room = %room_hash, peer_id, "peer joined")`); không log dữ liệu nhạy cảm ([security-guidelines](../security/security-guidelines.md)).
* **Module:** tách theo trách nhiệm như [05-relay-server](../design/05-relay-server.md); giới hạn kích thước ở [§1](#kích-thước).

### Hướng phụ thuộc (đường đi của lời gọi)
Lời gọi chỉ đi **từ tầng trên xuống tầng dưới**; tầng dưới không `use` tầng trên, không có vòng phụ thuộc giữa các module.

* **Giữa các crate:** `qqs-relay`, `qqs-loadtest` → `qqs-protocol`; `qqs-relay` → `qqs-loadtest` chỉ là dev-dependency (integration test). `qqs-protocol` và `qqs-crypto-wasm` là thư viện lá: không phụ thuộc crate nào của repo, `qqs-protocol` không phụ thuộc tokio.
* **Trong `qqs-relay`:**

```text
main
 └─ server | bench                 khởi động: dựng state từ config / cờ, mở listener
     ├─ http                       REST + route WS + /healthz, /metrics
     │   └─ ws                     (route /v1/ws)
     ├─ ws | wt                    transport: đọc/ghi frame, không biết về phòng
     │   └─ session                HELLO → JOIN_ROOM → chuyển frame vào phòng
     │       └─ room               registry + actor + fan-out
     │           └─ outbound, quota, stats
     └─ tls
lá (ai cũng dùng được, không import module nào của crate): config, origin, outbound, quota, stats
```

* Transport (`ws`, `wt`) chỉ nói chuyện với `session`, không gọi thẳng `room`. Room actor không biết transport hay HTTP: nó chỉ đẩy byte vào `Outbound`.
* Logic thuần (`config::validate`, `room` state, `policy`, quota) không phụ thuộc mạng để test được không cần socket.
* Ngoại lệ duy nhất: code test (`#[cfg(test)]`) được dùng tầng trên để dựng state thật (vd `http/tests.rs` gọi `server::build`).
* Module con thấy được phần private của module cha; dùng điều đó (vd `room/actor/fanout.rs`) thay vì mở `pub(crate)` cho cả crate.

### Test
* Unit test đặt trong `#[cfg(test)] mod tests` cùng file; integration test trong `crates/<crate>/tests/`.
* Logic thuần (`RoomState`, quota, codec) phải test được **không cần mạng**.
* Tên test mô tả hành vi: `lagging_receiver_does_not_block_others`.

## 3. TypeScript (`web/`)

### Công cụ
* pnpm (phiên bản cố định trong `packageManager`), Node LTS (≥ 24, `engines`); cài bằng `--frozen-lockfile`.
* TypeScript `strict: true`, `noUncheckedIndexedAccess: true`, `exactOptionalPropertyTypes: true`, `verbatimModuleSyntax: true`. Giữ TypeScript **6.0** cho tới khi typescript-eslint hỗ trợ TypeScript 7 (bản viết lại bằng Go): lint có kiểu cần API JS của trình biên dịch.
* ESLint (typescript-eslint `strictTypeChecked` + `stylisticTypeChecked`, react-hooks) + Prettier (`printWidth: 100`, nháy đơn); `pnpm lint`, `pnpm typecheck`, `pnpm test`, `pnpm build` phải sạch (CI chạy cả `pnpm audit --prod`).

### Phong cách
* Tên: `camelCase` cho biến / hàm, `PascalCase` cho type / component, `SCREAMING_SNAKE_CASE` cho hằng; file component `PascalCase.tsx`, file khác `kebab-case.ts`.
* **Không `any`**; dùng `unknown` + thu hẹp kiểu. Dữ liệu từ mạng luôn được validate bằng schema **valibot** trước khi dùng (vd `core/protocol/control-schema.ts`).
* Test và fixture (`*.test.ts`, `*.fixture.ts`) dùng `tsconfig.test.json` (có kiểu Node, vd đọc file `.wasm`); code app dùng `tsconfig.app.json`, không thấy API của Node.
* WASM SPAKE2 sinh bằng `pnpm wasm` vào `src/core/crypto/wasm/` (không commit); chỉ `core/crypto/pake.ts` được import nó.
* Kiểu bản tin trong `core/protocol` giữ **tên trường như trên dây** (`file_id`, `chunk_index`, snake_case) để khớp spec và test vectors; ra khỏi `core/protocol` thì đặt tên theo quy ước TS.
* Ưu tiên `type` + discriminated union cho bản tin, trạng thái; `switch` phải exhaustive (`assertNever`).
* **Ranh giới phụ thuộc:** `features → core → lib`; giữa các feature: `host`, `member` → `send`, `receive` → `room`; `core/` không import React. `eslint.config.js` cưỡng chế bằng `no-restricted-imports` theo từng lớp (`layer(...)`): `core` không dùng React / `features` / `ui` / `app` / `workers`; `lib` không dùng lớp nào khác; `ui` không biết `core`; `workers` không dùng React / `features` / `ui`.
* **Chuỗi giao diện:** không viết chuỗi hiển thị trong code; khóa tiếng Anh theo màn hình (`'update.reload'`), chuỗi tiếng Việt trong `src/locales/vi.ts`, tiếng Anh trong `en.ts`, lấy bằng `t(key)` (`lib/i18n.ts`). Thêm ngôn ngữ = thêm một object cùng kiểu `Messages`.
* **Nhị phân:** dùng `Uint8Array` / `DataView`; giữa main ↔ worker chỉ chuyển `File` (tham chiếu) hoặc transferable; không chuyển `ArrayBuffer` qua JSON / base64.
* **Async:** mọi Promise được `await` hoặc xử lý lỗi rõ ràng (`no-floating-promises`); hủy tác vụ bằng `AbortSignal`.
* **React:** component hàm + hooks; state phiên ở store của `features/room`; component trình bày trong `ui/` không biết về protocol.
* **Lỗi:** lỗi nghiệp vụ là giá trị có kiểu (`Result<T, E>` trong `lib/result.ts`: `{ ok: false, error }`), không throw chuỗi; mã lỗi khớp bảng trong [07-limits-and-quota](../design/07-limits-and-quota.md#mã-lỗi).

### Test
* Vitest cho `core/` (bắt buộc), Testing Library cho component quan trọng, Playwright cho E2E.
* File test cạnh file nguồn: `chunker.ts` → `chunker.test.ts`.

## 4. Cấu hình & bí mật

* `config/relay.example.toml` là mẫu được commit; `relay.toml` thật **không commit**.
* Biến môi trường ghi đè config có tiền tố `QQS_` (vd `QQS_BUDGET__MONTHLY_EGRESS`).

## 5. Tài liệu

* Thay đổi hành vi → cập nhật tài liệu thiết kế liên quan trong **cùng PR**.
* Quyết định kiến trúc mới / đảo ngược quyết định cũ → viết ADR ([docs/adr](../adr/README.md)).

## 6. Thay đổi protocol

Mọi thay đổi wire protocol hoặc crypto phải nằm trong **một PR** gồm:
1. Cập nhật [03-wire-protocol](../design/03-wire-protocol.md) và / hoặc [crypto-spec](../security/crypto-spec.md).
2. Cập nhật / thêm `protocol/test-vectors`.
3. Cập nhật codec Rust (`crates/qqs-protocol`) **và** TS (`web/src/core/protocol`).
4. Nếu không tương thích ngược: tăng `version` trong header, commit dùng `!` (xem [git-conventions](git-conventions.md)).
5. Gắn label `protocol` (và `security` nếu đụng crypto).
