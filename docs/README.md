# Tài liệu QuickQuickSend

> *Gửi ảnh và file nguyên bản, thật nhanh.* — PWA truyền file 1 → nhiều người, giữ nguyên từng byte, mã hóa đầu-cuối, qua Rust relay (WebSocket; WebTransport đang hoãn, [ADR-0011](adr/0011-defer-webtransport.md)).

## Bắt đầu đọc từ đâu

1. [Kiến trúc tổng thể](design/01-architecture.md) — bức tranh chung, thành phần, nguyên tắc.
2. [Roadmap](plan/roadmap.md) — đang ở giai đoạn nào, việc tiếp theo.
3. Tài liệu chuyên đề theo phần bạn làm (bảng dưới).

## Mục lục

### Thiết kế (`design/`)
| Tài liệu | Nội dung |
| :--- | :--- |
| [01-architecture](design/01-architecture.md) | Mục tiêu, phạm vi, thành phần, nguyên tắc, tech stack |
| [02-room-model](design/02-room-model.md) | Vai trò, mã ghép đôi, vòng đời phòng & người nhận, luồng chính |
| [03-wire-protocol](design/03-wire-protocol.md) | Header frame, định tuyến `peer_id`, danh sách bản tin, versioning |
| [04-transfer-and-resume](design/04-transfer-and-resume.md) | Pipeline gửi / nhận, fan-out, backpressure, bù chunk, resume |
| [05-relay-server](design/05-relay-server.md) | Cấu trúc crate, mô hình actor, hàng đợi, quota, observability |
| [06-web-client](design/06-web-client.md) | Cấu trúc `web/`, worker, TransportAdapter, màn hình, lưu trữ, lưu ý nền tảng |
| [07-limits-and-quota](design/07-limits-and-quota.md) | `relay.toml`, chế độ ngân sách, mã lỗi |
| [08-deployment](design/08-deployment.md) | Oracle A1, hiệu năng ước tính, tối ưu, triển khai, giám sát |
| [09-api-and-data-flow](design/09-api-and-data-flow.md) | REST API, endpoint WT/WS, schema bản tin, cách gửi / nhận dữ liệu từng bước, reconnect, xử lý lỗi |

### Bảo mật (`security/`)
| Tài liệu | Nội dung |
| :--- | :--- |
| [threat-model](security/threat-model.md) | Tài sản, đối tượng tấn công, mối đe dọa & biện pháp, rủi ro còn lại |
| [crypto-spec](security/crypto-spec.md) | PAKE, dẫn xuất khóa, `KEY_WRAP`, mã hóa chunk, lưu khóa |
| [security-guidelines](security/security-guidelines.md) | Phát triển an toàn, CSP, chuỗi cung ứng, vận hành, sự cố |

### Kế hoạch (`plan/`)
| Tài liệu | Nội dung |
| :--- | :--- |
| [roadmap](plan/roadmap.md) | 5 giai đoạn, việc cần làm, tiêu chí hoàn thành, rủi ro |
| [test-plan](plan/test-plan.md) | Tầng kiểm thử, benchmark, checklist trước release |
| [master-plan](plan/master-plan.md) | Bản kế hoạch tổng hợp gốc (tham khảo) |

### Quy ước (`conventions/`)
| Tài liệu | Nội dung |
| :--- | :--- |
| [code-conventions](conventions/code-conventions.md) | Rust, TypeScript, cấu hình, thay đổi protocol |
| [git-conventions](conventions/git-conventions.md) | Nhánh, Conventional Commits, PR, phát hành |

### Quyết định kiến trúc (`adr/`)
[Danh sách ADR](adr/README.md) · [Template](adr/template.md)

## Quy tắc cập nhật tài liệu

* Tài liệu chuyên đề là **nguồn chân lý**; `master-plan` chỉ để tham khảo lịch sử.
* Thay đổi hành vi / protocol / giới hạn → cập nhật tài liệu tương ứng **trong cùng PR**.
* Trạng thái tài liệu: `Draft` → `Accepted` (sau review Giai đoạn 0) → cập nhật theo phiên bản.
