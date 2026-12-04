# AWS deployment

This folder holds the AWS hosting baseline for The Polls.

- `cloudformation.yml` — ECS Fargate (API + web), Application Load Balancer,
  EFS volume for the SQLite database, CloudWatch logs, and IAM execution role.
- `../.github/workflows/aws-deploy.yml` — builds both images, pushes them to
  ECR, and creates/updates the stack from GitHub Actions.

Full walkthrough (secrets, OIDC role, TLS, DNS, operations):
[`../docs/AWS-DEPLOY.md`](../docs/AWS-DEPLOY.md).

The API must remain at exactly one task; SQLite on EFS is a single-writer store.
