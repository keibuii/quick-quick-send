# ADR-0005: Relay dùng mô hình actor theo phòng

* **Trạng thái:** Accepted
* **Ngày:** 2026-12-17

## Bối cảnh

State phòng (peers, subscriptions, bộ đếm) bị nhiều kết nối truy cập đồng thời. Dùng `DashMap`/`Mutex` chung dễ gây deadlock khi giữ guard qua `.await` và khó suy luận.

## Quyết định

Mỗi phòng là **một tokio task** sở hữu toàn bộ state, nhận `RoomCmd` qua channel bounded. `DashMap` chỉ dùng tra cứu `room_code → RoomHandle`.

## Hệ quả

* + Không lock trong logic phòng; `RoomState` test được không cần mạng.
* - Thêm một bước nhảy channel cho mỗi frame; actor phải không bao giờ `await` I/O.
