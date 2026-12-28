# Quy ước Git

## 1. Mô hình nhánh (trunk-based)

* `main`: luôn build được, luôn deploy được. **Được bảo vệ**: không push trực tiếp, bắt buộc PR + CI xanh.
* Nhánh làm việc ngắn hạn (≤ vài ngày), tách từ `main`, merge lại bằng PR.

| Tiền tố nhánh | Dùng cho | Ví dụ |
| :--- | :--- | :--- |
| `feat/` | Tính năng mới | `feat/relay-fanout` |
| `fix/` | Sửa lỗi | `fix/web-resume-bitmap` |
| `refactor/` | Tái cấu trúc, không đổi hành vi | `refactor/relay-room-actor` |
| `perf/` | Tối ưu hiệu năng | `perf/relay-zero-copy` |
| `docs/` | Chỉ tài liệu | `docs/crypto-spec-kdf` |
| `test/` | Chỉ test | `test/loadtest-lagging` |
| `chore/` | Build, CI, phụ thuộc | `chore/ci-cargo-deny` |
| `spike/` | Thử nghiệm, **không merge** | `spike/wtransport-safari` |

Tên nhánh: chữ thường, `kebab-case`, có thể thêm số issue: `feat/42-room-lock`.

## 2. Commit message — Conventional Commits

```text
<type>(<scope>)!: <mô tả ngắn, tiếng Anh, thể mệnh lệnh, ≤ 72 ký tự>

<thân: giải thích vì sao, bối cảnh, đánh đổi — xuống dòng ở ~72 ký tự>

<footer: Refs #12, Closes #34, BREAKING CHANGE: ...>
```

**`type`:** `feat`, `fix`, `refactor`, `perf`, `test`, `docs`, `build`, `ci`, `chore`, `revert`, `security`.

**`scope`:**

| Scope | Phạm vi |
| :--- | :--- |
| `protocol` | `crates/qqs-protocol`, `web/src/core/protocol`, `protocol/test-vectors` |
| `relay` | `crates/qqs-relay` |
| `crypto` | `crates/qqs-crypto-wasm`, `web/src/core/crypto` |
| `web` | `web/` (phần còn lại) |
| `loadtest` | `crates/qqs-loadtest` |
| `deploy` | `deploy/`, `config/` |
| `docs` | `docs/` |
| `ci` | `.github/` |

**Ví dụ**
```text
feat(relay): fan out DATA_CHUNK to subscribed receivers

Each receiver gets its own byte-bounded queue so a slow receiver
cannot stall the room. Lagging receivers skip live chunks and
catch up via RESUME_REQUEST.

Refs #18
```
```text
feat(protocol)!: widen chunk_index to u64

BREAKING CHANGE: DATA_CHUNK prefix grows from 20 to 24 bytes;
protocol version bumped to 0x02.
```

**Quy tắc**
* Mỗi commit là một thay đổi có nghĩa, build được. Không commit "wip", "fix typo" lẻ khi merge — gộp lại trước.
* Thay đổi không tương thích (protocol, config, API) dùng `!` + footer `BREAKING CHANGE:`.
* Thay đổi bảo mật nhạy cảm: thân commit không mô tả chi tiết cách khai thác trước khi bản vá được phát hành.
* Không ghi trailer liên kết phiên AI (vd `Claude-Session:`). Dòng `Co-Authored-By:` được phép.

## 3. Pull Request

* Tiêu đề PR theo định dạng commit (vì **squash merge** dùng tiêu đề PR làm commit message).
* Mô tả theo [`.github/pull_request_template.md`](../../.github/pull_request_template.md): *Vì sao*, *Thay đổi gì*, *Cách kiểm thử*, *Checklist*.
* Kích thước mục tiêu: < 400 dòng thay đổi (không tính test vectors / lockfile). Lớn hơn → tách PR.
* **Review:** dự án một người nên không bắt buộc approve (GitHub không cho tự approve PR của mình); tự đọc lại diff trước khi merge. PR có label `protocol` / `security` cần review kỹ phần đặc tả + test vectors.
* **CI bắt buộc xanh:** fmt, clippy, test Rust; lint, typecheck, test TS; test vectors; audit. `ci.yml` chạy đầy đủ trên mỗi PR, mỗi lần merge vào `main` và mỗi tag; branch protection chỉ bắt buộc job `ci-ok` (gom kết quả các job khác). `audit` chạy thêm mỗi thứ Hai vì lỗ hổng mới xuất hiện cả khi code không đổi.
* **Merge:** chỉ **squash merge**; xóa nhánh sau khi merge. Không rebase / force-push lên `main`.
* Force-push trên nhánh cá nhân được phép trước khi có review; sau khi có review, thêm commit mới thay vì force-push.

## 4. Phiên bản & phát hành

* **SemVer** chung cho cả dự án, tag `vX.Y.Z`: relay và web app luôn phát hành cùng nhau, cùng một phiên bản.
* **Protocol version** (`version` trong header) độc lập với SemVer; ghi trong ghi chú phát hành mỗi khi đổi.
* Chưa có `CHANGELOG.md`; danh sách thay đổi xem ở GitHub Releases và lịch sử commit.
* Phát hành: tạo tag trên `main` → CI build image lên `ghcr.io` và tạo GitHub release kèm bộ cài → chạy `./qqs.sh update` trên máy chủ ([hướng dẫn](../../deploy/docker/README.md#releasing)).
* Bản thử: tag `vX.Y.Z-rc.N`. CI tạo release dạng pre-release và không đổi nhãn image `latest`, chỉ đổi nhãn `rc`; `./qqs.sh update` báo có bản thử và hỏi, mặc định không cài.
* Hotfix: nhánh `fix/` từ `main` như bình thường, phát hành bản PATCH.

## 5. Những thứ không được commit

* Bí mật: `.env*`, `relay.toml`, khóa / chứng chỉ TLS (`*.pem`, `*.key`), token cloud.
* Artefact build: `target/`, `web/dist/`, `node_modules/`, `*.wasm` sinh ra từ build (trừ khi có ADR).
* File lớn > 5 MB (file mẫu test dùng script sinh ngẫu nhiên thay vì commit).
* File riêng của IDE / OS (`.DS_Store`, `.idea/`, `.vscode/` — trừ `.vscode/extensions.json` khuyến nghị).

## 6. Hook & công cụ (khuyến nghị)

* `pre-commit`: `cargo fmt`, `prettier --check` cho file thay đổi.
* `commit-msg`: kiểm tra Conventional Commits (commitlint).
* Bật **secret scanning** và **branch protection** cho `main` trên GitHub.
