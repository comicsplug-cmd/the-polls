# AWS deployment

The Polls runs as **one safe-Rust binary** on one EC2 instance, with SQLite on
a persistent encrypted EBS volume and database backups in a private S3 bucket.
This folder holds the CloudFormation template that provisions that host.

- `cloudformation.yml` — VPC with one public subnet, EC2 instance (Amazon Linux
  2023, Docker installed at boot), encrypted gp3 EBS data volume mounted at
  `/data`, Elastic IP, security group allowing only 80/443, IAM instance profile
  for SSM Session Manager and S3 backup writes, and a private versioned S3
  backup bucket with lifecycle expiry.
- `../Caddyfile` — Caddy terminates HTTPS and proxies everything to the single
  container on port 8080.
- `../../docker-compose.prod.yml` — production compose: `app` + `caddy`.

Full walkthrough (secrets, deploy, DNS, TLS, backups, updates):
[`../../docs/AWS-DEPLOY.md`](../../docs/AWS-DEPLOY.md).

The database is a single SQLite file. Run exactly one `app` container; never
scale the service horizontally. The EBS volume and S3 bucket are retained if
the stack is deleted.
