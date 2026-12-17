# Oracle Cloud — opening ports for the relay

Ports must be opened in **both places**; if either one is missing, clients cannot connect.

## 1. VCN Security List / NSG (Console)

| Direction | Protocol | Port | Source |
| :--- | :--- | :--- | :--- |
| Ingress | TCP | 443 | `0.0.0.0/0` |
| Ingress | UDP | 443 | `0.0.0.0/0` |
| Ingress | TCP | 22 | admin IP only |

## 2. iptables inside the VM (Oracle's Ubuntu image blocks by default)

```bash
sudo iptables -I INPUT 6 -m state --state NEW -p tcp --dport 443 -j ACCEPT
sudo iptables -I INPUT 6 -m state --state NEW -p udp --dport 443 -j ACCEPT
sudo netfilter-persistent save
```

Check with `sudo iptables -L INPUT -n --line-numbers`: both rules must come **before** the `REJECT` rule.

See also: [docs/design/08-deployment.md](../../docs/design/08-deployment.md).
