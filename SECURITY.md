# Security policy

## Reporting a vulnerability

Please report vulnerabilities privately, not in a public issue or pull request:
open the repository's **Security** tab and choose
[Report a vulnerability](https://github.com/keibuii/quick-quick-send/security/advisories/new).

Say what is affected, how to reproduce it and what an attacker gains. Leave out
real PINs, room links and other people's files.

You get an answer within 72 hours. Details are published once a fix is released.

## Supported versions

Only the newest release gets security fixes. Servers update with `./qqs.sh update`
([deploy/docker](deploy/docker/README.md)).

## Scope

What the app protects against, and what it does not, is in the
[threat model](docs/security/threat-model.md) (Vietnamese).
