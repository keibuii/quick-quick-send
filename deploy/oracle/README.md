# Oracle Cloud — mở cổng cho relay

Phải mở ở **cả hai nơi**, thiếu một nơi là client không kết nối được.

## 1. VCN Security List / NSG (Console)

| Hướng | Giao thức | Cổng | Nguồn |
| :--- | :--- | :--- | :--- |
| Ingress | TCP | 443 | `0.0.0.0/0` |
| Ingress | UDP | 443 | `0.0.0.0/0` |
| Ingress | TCP | 22 | IP quản trị |

## 2. iptables trong VM (image Ubuntu của Oracle chặn sẵn)

```bash
sudo iptables -I INPUT 6 -m state --state NEW -p tcp --dport 443 -j ACCEPT
sudo iptables -I INPUT 6 -m state --state NEW -p udp --dport 443 -j ACCEPT
sudo netfilter-persistent save
```

Kiểm tra: `sudo iptables -L INPUT -n --line-numbers` — hai rule trên phải nằm **trước** rule `REJECT`.

Xem thêm: [docs/design/08-deployment.md](../../docs/design/08-deployment.md).
