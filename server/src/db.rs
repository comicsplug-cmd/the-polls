use crate::config::Config;
use crate::prelude::*;

pub(crate) async fn connect_db(url: &str) -> Result<SqlitePool, sqlx::Error> {
    let options = SqliteConnectOptions::from_str(url)?
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
        .busy_timeout(Duration::from_secs(8));
    SqlitePool::connect_with(options).await
}

pub(crate) async fn seed_elections(db: &SqlitePool) -> Result<(), Box<dyn std::error::Error>> {
    #[derive(Deserialize)]
    struct Seed {
        elections: Vec<SeedElection>,
    }
    #[derive(Deserialize)]
    struct SeedElection {
        slug: String,
        title: String,
        region: String,
        election_date: String,
        open_at: String,
        close_at: String,
        included: bool,
        roster_status: String,
        source_url: String,
        source_label: String,
        candidates: Vec<SeedCandidate>,
    }
    #[derive(Deserialize)]
    struct SeedCandidate {
        party: String,
        name: String,
        running_mate: Option<String>,
    }
    let seed: Seed = serde_json::from_str(include_str!("../../data/seed/elections.json"))?;
    for election in seed.elections {
        sqlx::query("INSERT INTO elections(slug,title,region,election_date,open_at,close_at,included,roster_status,source_url,source_label) VALUES(?,?,?,?,?,?,?,?,?,?) ON CONFLICT(slug) DO UPDATE SET title=excluded.title,region=excluded.region,election_date=excluded.election_date,open_at=excluded.open_at,close_at=excluded.close_at,included=excluded.included,roster_status=excluded.roster_status,source_url=excluded.source_url,source_label=excluded.source_label")
            .bind(&election.slug).bind(&election.title).bind(&election.region)
            .bind(&election.election_date).bind(&election.open_at).bind(&election.close_at)
            .bind(election.included).bind(&election.roster_status).bind(&election.source_url)
            .bind(&election.source_label).execute(db).await?;
        let election_id: i64 = sqlx::query_scalar("SELECT id FROM elections WHERE slug=?")
            .bind(&election.slug)
            .fetch_one(db)
            .await?;
        for candidate in election.candidates {
            sqlx::query("INSERT INTO candidates(election_id,party,name,running_mate) VALUES(?,?,?,?) ON CONFLICT(election_id,party) DO UPDATE SET name=excluded.name,running_mate=excluded.running_mate")
                .bind(election_id).bind(candidate.party).bind(candidate.name).bind(candidate.running_mate)
                .execute(db).await?;
        }
    }
    Ok(())
}

pub(crate) async fn seed_admin(db: &SqlitePool, config: &Config) -> Result<(), sqlx::Error> {
    if let Some(hash) = &config.admin_password_hash {
        sqlx::query("INSERT INTO admins(username,password_hash,created_at) VALUES(?,?,?) ON CONFLICT(username) DO UPDATE SET password_hash=excluded.password_hash,active=1")
            .bind(&config.admin_username).bind(hash).bind(Utc::now().to_rfc3339()).execute(db).await?;
    }
    Ok(())
}
pub(crate) async fn audit(
    db: &SqlitePool,
    admin_id: i64,
    action: &str,
    target: &str,
    detail: Value,
) {
    let _ = sqlx::query(
        "INSERT INTO admin_audit(admin_id,action,target,created_at,detail) VALUES(?,?,?,?,?)",
    )
    .bind(admin_id)
    .bind(action)
    .bind(target)
    .bind(Utc::now().to_rfc3339())
    .bind(detail.to_string())
    .execute(db)
    .await;
}
