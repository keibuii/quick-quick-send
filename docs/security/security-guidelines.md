# Hướng dẫn Bảo mật (Phát triển & Vận hành)

> Trạng thái: **Draft v0.1** · Liên quan: [threat-model](threat-model.md), [crypto-spec](crypto-spec.md)

## 1. Phát triển an toàn

### Chung
* Mọi thay đổi trong `core/crypto`, `crates/qqs-crypto-wasm`, `crates/qqs-protocol` hoặc kiểm tra giới hạn ở relay cần **label `security`** và ít nhất 1 reviewer.
* Không tự viết primitive mật mã; chỉ dùng thư viện trong [crypto-spec](crypto-spec.md#1-primitive--thư-viện).
* So sánh MAC / token bằng hàm hằng thời gian (`subtle::ConstantTimeEq` / so sánh trên `ArrayBuffer` không thoát sớm).
* Không bao giờ log: PIN, secret, khóa, `session_token`, tên file, nội dung payload.

### Relay (Rust)
* `#![forbid(unsafe_code)]` cho `qqs-protocol` và `qqs-relay`.
* Kiểm tra `length` **trước** khi cấp phát / đọc payload; mọi giới hạn đọc từ config, không hard-code.
* Parse JSON với giới hạn kích thước và `deny_unknown_fields` chỉ ở bản tin relay xử lý (bản tin chuyển tiếp không parse).
* Lỗi của một peer không được làm sập actor / process.
* `cargo audit` + `cargo deny` (license, advisory, nguồn crate) trong CI.

### Web (TypeScript)
* TypeScript `strict`; không `eval`, `new Function`, `innerHTML` với dữ liệu ngoài.
* Tên file / `device_name` từ peer luôn render dạng text, cắt độ dài, hiển thị phần mở rộng thật.
* Không script / font / analytics bên thứ ba. Mọi phụ thuộc được khóa (`pnpm-lock.yaml`), `pnpm audit` trong CI.
* **Content-Security-Policy** (phục vụ qua header):
  ```text
  default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self' https://relay.<domain> wss://relay.<domain>;
  img-src 'self' blob: data:; style-src 'self'; worker-src 'self' blob:; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'
  ```
* Thêm: `Referrer-Policy: no-referrer` (tránh lộ `#fragment` qua referrer), `Permissions-Policy` chỉ bật `camera` (quét QR), `X-Content-Type-Options: nosniff`, `Strict-Transport-Security`.
* Xóa `#k=...` khỏi thanh địa chỉ ngay sau khi đọc (`history.replaceState`).

## 2. Chuỗi cung ứng & phát hành
* Build frontend tái lập được (khóa phiên bản Node / pnpm, `--frozen-lockfile`).
* Bản phát hành gắn tag git; artefact build từ CI, kèm SHA-256 của bundle.
* Frontend được phục vụ **tách khỏi** relay (hosting tĩnh), giảm rủi ro một máy chủ bị chiếm quyền phá được E2EE (TH-13).
* Dependabot / Renovate cho cả Cargo và pnpm; cập nhật bảo mật được ưu tiên.
* GitHub Actions ghim theo mã commit (tag có thể bị dời sang mã khác), kèm phiên bản trong chú thích để Dependabot cập nhật.

## 3. Bí mật & cấu hình
* Không commit bí mật (`.env`, khóa TLS, token cloud). `.gitignore` chặn sẵn; bật secret scanning trên repo.
* Chứng chỉ TLS và `relay.toml` thật chỉ nằm trên server (quyền `600`, user riêng `qqs`).
* Với Docker ([`deploy/docker`](../../deploy/docker/README.md)): bí mật duy nhất (URL healthcheck) nằm trong `.env` quyền `600`; `relay.toml` chỉ chứa giới hạn nên để `644` cho container đọc được.
* SSH chỉ bằng khóa, tắt đăng nhập root, giới hạn IP.

## 4. Vận hành
* Relay chạy bằng user không đặc quyền; systemd `NoNewPrivileges`, `ProtectSystem=strict`, `CapabilityBoundingSet=CAP_NET_BIND_SERVICE`. Với Docker: user `10001`, `read_only`, `cap_drop: [ALL]`, `no-new-privileges`.
* Cập nhật OS tự động cho bản vá bảo mật (`unattended-upgrades`).
* Log giữ 7 ngày (Docker: xoay theo dung lượng, 5 × 10 MB mỗi container, thường hết trước 7 ngày); không chứa IP thô (băm có salt xoay vòng hằng ngày) — đủ để điều tra lạm dụng ngắn hạn.
* Giám sát: tỉ lệ `PROTOCOL_VIOLATION`, `RATE_LIMITED`, PAKE thất bại tăng đột biến → cảnh báo.

## 5. Xử lý sự cố
1. **Phát hiện** (cảnh báo / báo cáo) → ghi nhận thời điểm, phạm vi.
2. **Ngăn chặn:** chuyển `[budget]` sang tạm dừng, chặn IP / dải IP, hoặc dừng relay.
3. **Khắc phục:** vá, xoay vòng chứng chỉ / khóa SSH nếu nghi lộ.
4. **Tổng kết:** ghi lại trong `docs/security/incidents/YYYY-MM-DD-<slug>.md` (không chứa dữ liệu cá nhân).

## 6. Báo cáo lỗ hổng
* Kênh: báo cáo riêng tư trên GitHub (tab **Security** → *Report a vulnerability*), hướng dẫn trong [`SECURITY.md`](../../SECURITY.md). Không mở issue công khai cho lỗ hổng.
* Phản hồi trong 72 h; công bố sau khi có bản vá.

## 7. Checklist bảo mật trước release
* [ ] Toàn bộ test vectors crypto & protocol pass trên Rust và TS.
* [ ] `cargo audit`, `cargo deny`, `pnpm audit` không còn lỗi mức High trở lên.
* [ ] CSP & header bảo mật đúng trên môi trường production (gồm `form-action 'none'`, `Strict-Transport-Security`).
* [ ] Các mục **Bảo mật** trong [test-plan](../plan/test-plan.md) pass.
* [ ] Log production không chứa IP thô, token, tên file.
