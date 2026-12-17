# Security Policy

Ferry runs SSH and AWS Session Manager on your behalf, so security reports are welcome.

**Please do not open a public issue for vulnerabilities.** Use [GitHub private vulnerability reporting](https://github.com/tranvix0910/ferry/security/advisories/new).

Known, accepted exposure: like AWS CLI, Ferry passes the short-lived `StartSession` response to `session-manager-plugin` as a command-line argument. See [docs/PLAN.md §8.1](docs/PLAN.md).
