# Deploying The Polls on AWS

This is the GitHub-first path: GitHub Actions builds both images, pushes them to
Amazon ECR, and creates/updates the CloudFormation stack. Nothing is built or
pushed from a local machine.

Stack: [`deploy/aws/cloudformation.yml`](../deploy/aws/cloudformation.yml)
Workflow: [`.github/workflows/aws-deploy.yml`](../.github/workflows/aws-deploy.yml)

## What gets created

```
                    Internet
                       │
              ┌────────▼─────────┐
              │  Application LB  │  :80  (and :443 when TLS is configured)
              └───┬──────────┬───┘
        /api/*    │          │    everything else
        ┌─────────▼──┐   ┌───▼─────────┐
        │ ECS: api   │   │ ECS: web    │
        │ Axum :8080 │   │ Next :3000  │
        └─────┬──────┘   └─────────────┘
              │ EFS mount /data
        ┌─────▼──────┐
        │ EFS: SQLite│  polls.sqlite (persistent)
        └────────────┘
```

- One internet-facing ALB. `/api/*` is routed to the API target group; every
  other path goes to the Next.js target group.
- Two ECS Fargate services (`<ProjectName>-api`, `<ProjectName>-web`).
- An Amazon EFS file system mounted at `/data`, holding the SQLite database.
- Two ECR repositories (`<ProjectName>/api`, `<ProjectName>/web`) created by the
  workflow on first run.
- CloudWatch log groups `/ecs/<ProjectName>/api` and `/ecs/<ProjectName>/web`.
- API secrets pulled at runtime from AWS Secrets Manager.

> **Important:** the API must always run exactly **one** task. SQLite on EFS is a
> single-writer store. To scale horizontally later, move the database to RDS.

## Order of operations

1. **Certificate first** — request and validate the ACM certificate. This needs
   DNS records but no hosting, and it takes a few minutes to reach `ISSUED`.
2. **Hosting second** — deploy the stack; it creates the ALB and returns its DNS
   name.
3. **DNS last** — point the domain at the ALB now that the target exists.
4. Verify HTTPS.

Pointing DNS before the ALB exists resolves to nothing, and the stack refuses to
attach an unvalidated certificate, so this order avoids a failed deploy.

## Prerequisites

- AWS CLI v2 configured with an account you administer.
- Permission to create VPC, ECS, ECR, ALB, EFS, IAM, CloudFormation and logs.
- (For HTTPS) a domain and an ACM certificate in the same region as the stack.
- Admin access to the GitHub repository.

All examples use region `eu-north-1` and the default project name `the-polls`.
Change them consistently if you use something else.

## 1. Create the application secret

The stack reads five API secrets from one Secrets Manager JSON secret. Generate
the values first. The admin password hash must be an Argon2 PHC string produced
by the API itself:

```sh
printf 'a-strong-16-plus-character-password' \
  | cargo run --manifest-path server/Cargo.toml -- --hash-password
```

Generate the two HMAC keys with `openssl rand -hex 32` (or any 32-byte random
hex). Then create the secret:

```sh
aws secretsmanager create-secret \
  --name the-polls/app \
  --region eu-north-1 \
  --description "The Polls runtime secrets" \
  --secret-string '{
    "PAYSTACK_SECRET_KEY": "sk_live_…",
    "DEVICE_FINGERPRINT_HMAC_KEY": "…",
    "CARD_FINGERPRINT_HMAC_KEY": "…",
    "ADMIN_PASSWORD_HASH": "$argon2id$v=19$m=19456,t=2,p=1$…",
    "ADMIN_SESSION_HMAC_KEY": "…"
  }'
```

Keep the returned `ARN`. Rotate a key later with:

```sh
aws secretsmanager put-secret-value --secret-id the-polls/app --secret-string '{ … }'
aws ecs update-service --cluster the-polls --service the-polls-api --force-new-deployment
```

Paid polling stays off in this stack (`PAID_POLLING_ENABLED=false`). Turn it on
only after every launch gate is genuinely complete, by editing the API task
definition environment in `cloudformation.yml` (or moving the flags to another
secret).

## 2. HTTPS certificate (do this first)

The ALB cannot serve HTTPS until the certificate is **ISSUED**, so request it
before deploying the stack. ACM public certificates are free.

```sh
aws acm request-certificate \
  --region eu-north-1 \
  --domain-name thepolls.site \
  --subject-alternative-names www.thepolls.site \
  --validation-method DNS
```

Take the `CertificateArn` from the output, then read the DNS validation records:

```sh
aws acm describe-certificate --region eu-north-1 \
  --certificate-arn <CERT_ARN> \
  --query 'Certificate.DomainValidationOptions[].[DomainName,ResourceRecord.Name,ResourceRecord.Type,ResourceRecord.Value]' \
  --output table
```

Add each `CNAME` at your DNS host, then poll until the status is `ISSUED`:

```sh
aws acm describe-certificate --region eu-north-1 --certificate-arn <CERT_ARN> \
  --query 'Certificate.Status'
```

With Namecheap, the **Host** field is the record name *without* the zone suffix
(Namecheap appends `thepolls.site`), and the **Value** is the full target without
a trailing dot. For the two records above that looks like:

| Type | Host | Value |
| --- | --- | --- |
| CNAME | `_542d…` | `_5057….acm-validations.aws` |
| CNAME | `_72d8….www` | `_670f….acm-validations.aws` |

If you skip this step, deploy without `AWS_DOMAIN_NAME`/`AWS_CERTIFICATE_ARN`:
the ALB serves plain HTTP on its own DNS name and the admin cookie is issued
without `Secure` (fine for a private preview, not for public use).


## 3. Create the GitHub OIDC role

This lets GitHub Actions assume an AWS role without long-lived access keys.

```sh
ACCOUNT_ID=$(aws sts get-caller-identity --query Account --output text)

# One-time: register GitHub's OIDC provider (safe to skip if it already exists).
aws iam create-open-id-connect-provider \
  --url https://token.actions.githubusercontent.com \
  --client-id-list sts.amazonaws.com \
  --thumbprint-list 6938fd4d98bab03faadb97b34396831e3780aea1 || true

cat > trust.json <<EOF
{
  "Version": "2012-10-17",
  "Statement": [{
    "Effect": "Allow",
    "Principal": { "Federated": "arn:aws:iam::${ACCOUNT_ID}:oidc-provider/token.actions.githubusercontent.com" },
    "Action": "sts:AssumeRoleWithWebIdentity",
    "Condition": {
      "StringEquals": { "token.actions.githubusercontent.com:aud": "sts.amazonaws.com" },
      "StringLike": { "token.actions.githubusercontent.com:sub": "repo:comicsplug-cmd/the-polls:ref:refs/heads/main" }
    }
  }]
}
EOF

aws iam create-role \
  --role-name the-polls-github-deploy \
  --assume-role-policy-document file://trust.json

# Broad build/deploy permissions. Tighten to your policy requirements if needed.
aws iam attach-role-policy \
  --role-name the-polls-github-deploy \
  --policy-arn arn:aws:iam::aws:policy/PowerUserAccess

# PowerUserAccess excludes IAM, but the stack creates the ECS execution role.
cat > iam.json <<EOF
{
  "Version": "2012-10-17",
  "Statement": [{
    "Effect": "Allow",
    "Action": [
      "iam:GetRole", "iam:CreateRole", "iam:DeleteRole",
      "iam:PutRolePolicy", "iam:DeleteRolePolicy",
      "iam:AttachRolePolicy", "iam:DetachRolePolicy", "iam:PassRole",
      "iam:CreateServiceLinkedRole"
    ],
    "Resource": "*"
  }]
}
EOF

aws iam put-role-policy \
  --role-name the-polls-github-deploy \
  --policy-name the-polls-cfn-iam \
  --policy-document file://iam.json
```

## 4. Set repository variables

```sh
REPO=comicsplug-cmd/the-polls

gh variable set AWS_ROLE_ARN --repo "$REPO" \
  --body "arn:aws:iam::${ACCOUNT_ID}:role/the-polls-github-deploy"
gh variable set AWS_SECRET_ARN --repo "$REPO" \
  --body "arn:aws:secretsmanager:eu-north-1:${ACCOUNT_ID}:secret:the-polls/app-XXXXXX"
gh variable set AWS_REGION --repo "$REPO" --body "eu-north-1"

# Optional, only when using a custom HTTPS hostname:
gh variable set AWS_DOMAIN_NAME --repo "$REPO" --body "polls.example.com"
gh variable set AWS_CERTIFICATE_ARN --repo "$REPO" --body "arn:aws:acm:eu-north-1:${ACCOUNT_ID}:certificate/…"

# Optional overrides:
# gh variable set AWS_PROJECT_NAME --repo "$REPO" --body "the-polls"
# gh variable set AWS_STACK_NAME  --repo "$REPO" --body "the-polls"

# Canonical origin for metadata, sitemap, robots, and JSON-LD. Defaults to
# https://$AWS_DOMAIN_NAME when a domain is configured.
gh variable set NEXT_PUBLIC_SITE_URL --repo "$REPO" --body "https://polls.example.com"

# Early launch: bypass open_at, keep close_at and force-close.
gh variable set OPEN_POLLS_NOW --repo "$REPO" --body "true"
```

The workflow is skipped until `AWS_ROLE_ARN` and `AWS_SECRET_ARN` are present.

## 5. Deploy

Push to `main` (changes under `server/`, `web/`, `data/` or `deploy/aws/`), or
run it manually:

```sh
gh workflow run aws-deploy.yml --repo comicsplug-cmd/the-polls
```

The first run creates the ECR repositories, builds and pushes both images, then
creates the stack. The API service waits for EFS and the ALB target group, and
comes up on `/api/health/ready`.

Watch progress:

```sh
aws cloudformation describe-stack-events --stack-name the-polls \
  --query 'StackEvents[0:10].[Timestamp,LogicalResourceId,ResourceStatus]' --output table
gh run watch --repo comicsplug-cmd/the-polls
```

## 6. Point DNS at the load balancer

Deploy the stack first so the ALB exists, then read its DNS name:

```sh
aws elbv2 describe-load-balancers --names the-polls-alb \
  --query 'LoadBalancers[0].DNSName' --output text
```

### Namecheap (BasicDNS)

In **Domain List → thepolls.site → Manage → Advanced DNS**:

1. Delete the parking records:
   - `A Record`, Host `@` → `162.255.119.201`
   - `CNAME Record`, Host `www` → `parkingpage.namecheap.com`
2. Add the apex record. A `CNAME` is **not allowed** at the root (it breaks the
   zone and email), so use Namecheap's **ALIAS Record**:
   - Type `ALIAS Record`, Host `@`, Value `<ALB DNS name>`, TTL Automatic.
3. Add the `www` record:
   - Type `CNAME Record`, Host `www`, Value `<ALB DNS name>`, TTL Automatic.

`<ALB DNS name>` looks like
`the-polls-alb-1234567890.eu-north-1.elb.amazonaws.com` — no `http://`, no
trailing dot. Both names resolve to the same ALB; the certificate covers
`thepolls.site` and `www.thepolls.site`.

If you use Route 53 instead, create a hosted zone for the domain, delegate the
registrar's nameservers to it, and add `A`/`AAAA` **alias** records at the apex
and `www` pointing at the ALB.

Verify (DNS can take a few minutes, and Namecheap ALIAS can take longer):

```sh
curl -fsS https://thepolls.site/api/health/ready
```


## Operations

- **Change the console username and password:** run
  `./scripts/set-admin-credentials.sh`. It prompts for both, hashes the password
  with the API binary, writes them into the `the-polls/app` secret and forces a
  new ECS deployment. Both values live in the secret, so no template edit or
  redeploy of the stack is needed. The console is not linked from the site and
  is disallowed in `robots.txt`.
- **Logs:** `aws logs tail /ecs/the-polls/api --follow`
- **Force a redeploy:** `aws ecs update-service --cluster the-polls --service the-polls-api --force-new-deployment`
- **Backups:** the SQLite file lives on EFS. Enable AWS Backup for the file
  system, or take a logical backup from a task with
  `sqlite3 /data/polls.sqlite ".backup '/data/backup-$(date +%F).sqlite'"`.
  Test a restore before launch; EFS durability is not a backup.
- **Costs (rough):** 2 Fargate tasks + ALB + EFS + ECR + logs usually lands
  around US$40–70/month in a small region. Scale CPU/memory with the
  `ApiCpu`/`ApiMemory`/`WebCpu`/`WebMemory` parameters.
- **Do not raise `ApiDesiredCount`.** It is capped at 1 on purpose.

## Troubleshooting

| Symptom | Check |
| --- | --- |
| Task stops immediately | `aws logs tail /ecs/the-polls/api`; confirm all five secret keys exist. |
| 503 from the ALB | Target group health; `curl` `/api/health/ready` from a task. |
| `CannotPullContainerError` | The ECR repo/image must exist before the stack starts; run the workflow. |
| EFS write failure | Access point must stay `uid/gid 10001`; the API image runs as `polls` (10001). |
| Admin login not sticking | Set a domain + certificate so `COOKIE_SECURE=true`, or use HTTPS termination in front. |

## Web-only alternative (Amplify Hosting)

If you only want the read-only showcase, connect `web/` to AWS Amplify Hosting.
Without `API_SERVER_BASE` it serves the labelled preview data and disables
voting, receipts and admin actions. That is not the live paid service; the full
experience needs this API stack.
