//! Owner-managed personal caps. Admission continues to use the existing
//! charging rules; these views neither reserve nor move credits.
use super::*;
use serde::{Deserialize, Deserializer};

const MAX_WEB_REVISION: i64 = 9_007_199_254_740_991;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PersonalBudgetInput {
    period: String,
    limit_credits: String,
    // Require an explicit null for creation; omission is not a write intent.
    #[serde(deserialize_with = "revision")]
    expected_revision: Option<i64>,
}

fn revision<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<i64>, D::Error> {
    Option::<i64>::deserialize(deserializer)
}

#[derive(Serialize)]
pub(crate) struct PersonalBudget {
    id: String,
    scope: &'static str,
    account_id: Option<i64>,
    user_id: i64,
    issuer_user_id: i64,
    period: String,
    revision: i64,
    limit_credits: String,
    unlimited: bool,
    consumed_credits: String,
    reserved_credits: String,
    remaining_credits: Option<String>,
    window_start: i64,
    window_end: i64,
    can_edit: bool,
}

#[derive(Serialize)]
pub(crate) struct PersonalBudgets {
    version: u8,
    items: Vec<PersonalBudget>,
}

impl PersonalBudgetInput {
    fn validate(&self) -> Result<i64> {
        let v = &self.limit_credits;
        if !matches!(self.period.as_str(), "day" | "month")
            || self
                .expected_revision
                .is_some_and(|r| !(1..MAX_WEB_REVISION).contains(&r))
            || v.is_empty()
            || v.len() > 19
            || (v.len() > 1 && v.starts_with('0'))
            || !v.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(IdentityError::Invalid);
        }
        v.parse().map_err(|_| IdentityError::Invalid)
    }
}

fn own_personal_session(actor: Principal) -> Result<i64> {
    if actor.credential_kind != CredentialKind::Session
        || actor.owner.kind != AccountKind::Personal
        || actor.owner.id != actor.user_id
    {
        return Err(IdentityError::Forbidden);
    }
    Ok(actor.user_id)
}

async fn read(
    c: &mut PgConnection,
    user: i64,
    period: Option<&str>,
) -> Result<Vec<PersonalBudget>> {
    // Self caps include spending across all payers and keys. Aggregate the
    // same facts as charging admission, independent of budget ID/revision.
    let rows = sqlx::query(
        r#"WITH rules AS (
            SELECT b.id,b.period,b.revision,b.limit_credits,b.unlimited,w.start_at,w.end_at
            FROM core_charging.budgets b
            CROSS JOIN LATERAL core_charging.period_window(
                b.period,b.anchor,b.seconds,floor(extract(epoch FROM transaction_timestamp()))::bigint
            ) w
            WHERE b.scope='self' AND b.user_id=$1 AND b.issuer_user_id=$1
                AND b.period IN ('day','month') AND ($2::text IS NULL OR b.period=$2)
        ), totals AS (
            SELECT b.*,
                (SELECT coalesce(sum(core_charging.committed_credits(state,reserved,settled,refunded))
                    FILTER (WHERE state='settled'),0) FROM core_charging.requests
                    WHERE actor_user_id=$1 AND authorized_at>=b.start_at AND authorized_at<b.end_at)
                + (SELECT coalesce(sum(amount_credits-refunded),0) FROM core_charging.external_consumption
                    WHERE actor_user_id=$1 AND authorized_at>=b.start_at AND authorized_at<b.end_at)
                + (SELECT coalesce(sum(consumed_credits),0) FROM core_charging.budget_opening_consumption
                    WHERE scope='self' AND user_id=$1 AND period=b.period AND anchor=0 AND seconds=0
                        AND start_at=b.start_at AND end_at=b.end_at) AS consumed,
                (SELECT coalesce(sum(core_charging.committed_credits(state,reserved,settled,refunded))
                    FILTER (WHERE state IN ('reserved','streaming','reconcile')),0) FROM core_charging.requests
                    WHERE actor_user_id=$1 AND authorized_at>=b.start_at AND authorized_at<b.end_at) AS held
            FROM rules b
        )
        SELECT id::text AS id,period,revision,limit_credits::text AS limit_credits,unlimited,start_at,end_at,
            consumed::text,held::text,
            CASE WHEN unlimited THEN NULL ELSE greatest(limit_credits-consumed-held,0)::text END AS remaining
        FROM totals ORDER BY period"#,
    )
    .bind(user)
    .bind(period)
    .fetch_all(c)
    .await?;
    rows.into_iter()
        .map(|r| {
            let rev = r.try_get("revision")?;
            Ok(PersonalBudget {
                id: r.try_get("id")?,
                scope: "self",
                account_id: None,
                user_id: user,
                issuer_user_id: user,
                period: r.try_get("period")?,
                revision: rev,
                limit_credits: r.try_get("limit_credits")?,
                unlimited: r.try_get("unlimited")?,
                consumed_credits: r.try_get("consumed")?,
                reserved_credits: r.try_get("held")?,
                remaining_credits: r.try_get("remaining")?,
                window_start: r.try_get("start_at")?,
                window_end: r.try_get("end_at")?,
                can_edit: rev < MAX_WEB_REVISION,
            })
        })
        .collect()
}

impl IdentityStore {
    pub(crate) async fn personal_budgets(&self, secret: &str) -> Result<PersonalBudgets> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *tx)
            .await?;
        let id = own_personal_session(authenticate(&mut tx, secret, false).await?)?;
        let items = read(&mut tx, id, None).await?;
        tx.commit().await?;
        Ok(PersonalBudgets { version: 1, items })
    }

    pub(crate) async fn save_personal_budget(
        &self,
        secret: &str,
        input: &PersonalBudgetInput,
    ) -> Result<PersonalBudget> {
        let limit = input.validate()?;
        let mut tx = self.pool.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL SERIALIZABLE")
            .execute(&mut *tx)
            .await?;
        let user = own_personal_session(session(&mut tx, secret).await?)?;
        let changed: Option<i64> = match input.expected_revision {
            None => sqlx::query_scalar(
                "INSERT INTO core_charging.budgets(scope,user_id,issuer_user_id,period,limit_credits)
                 VALUES ('self',$1,$1,$2,$3) ON CONFLICT DO NOTHING RETURNING id",
            )
            .bind(user)
            .bind(&input.period)
            .bind(limit)
            .fetch_optional(&mut *tx)
            .await?,
            Some(expected) => sqlx::query_scalar(
                "UPDATE core_charging.budgets SET limit_credits=$3,unlimited=FALSE,
                 display_limit_credits=NULL,revision=revision+1
                 WHERE scope='self' AND user_id=$1 AND issuer_user_id=$1 AND period=$2
                    AND revision=$4 RETURNING id",
            )
            .bind(user)
            .bind(&input.period)
            .bind(limit)
            .bind(expected)
            .fetch_optional(&mut *tx)
            .await?,
        };
        let result = read(&mut tx, user, Some(&input.period))
            .await?
            .pop()
            .ok_or(IdentityError::Conflict)?;
        if let Some(id) = changed {
            sqlx::query(
                "INSERT INTO core_charging.policy_events(actor_user_id,budget_id,detail)
                 VALUES ($1,$2,$3)",
            )
            .bind(user)
            .bind(id)
            .bind(json!({
                "action": "personal_budget.save",
                "period": input.period,
                "limit_credits": limit,
                "revision": result.revision
            }))
            .execute(&mut *tx)
            .await?;
        } else if result.revision != input.expected_revision.unwrap_or(0) + 1
            || result.unlimited
            || result.limit_credits != input.limit_credits
        {
            // Only the same immediately prior command can be replayed without
            // another policy write. Genuine stale edits never overwrite.
            return Err(IdentityError::Conflict);
        }
        tx.commit().await?;
        Ok(result)
    }
}
