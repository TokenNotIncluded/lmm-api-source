//! Independent Git shop funding. Git owns stock/delivery; Core owns every
//! authorization, frozen quote, hold, provider proof and fee settlement.
mod merchant;
pub mod rpc;
use super::{CommerceStore, Error, Result, hash_id, hex, native};
use crate::{
    accounts::{Account, AccountKind},
    billing::{
        Credits, charging,
        ledger::{Action, Outcome, Request as LedgerRequest, Wallet},
    },
    identity::{CredentialKind, Principal},
};
use rand::{TryRng as _, rngs::SysRng};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Row, Transaction, types::Json};
use std::sync::Arc;
use zeroize::Zeroizing;

pub use merchant::{MerchantPublic, Policy};
pub const SCHEMA: &str = include_str!("../../schema/git_store.sql");
const SCOPE: &str = "core-gitstore";
const MAX_AMOUNT: i64 = 9_000_000_000_000_000;
const MAX_PENDING_EXTERNAL: i64 = 32;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Price {
    pub amount: i64,
    pub unit: String,
}
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FrozenOrder {
    #[serde(default)]
    pub id: String,
    pub product_id: String,
    pub product_title: String,
    pub seller_id: i64,
    pub buyer_id: i64,
    pub quantity: i64,
    pub total: Price,
    pub payment_method: String,
    #[serde(default)]
    pub fee_amount: i64,
    #[serde(default)]
    pub seller_amount: i64,
    #[serde(default)]
    pub quote_reference: String,
    #[serde(default)]
    pub created_at: i64,
}
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct QuoteBasis {
    product_id: String,
    product_title: String,
    seller_id: i64,
    buyer_id: i64,
    quantity: i64,
    total: Price,
    payment_method: String,
}
impl FrozenOrder {
    fn basis(&self) -> Result<QuoteBasis> {
        if !hash_id(&self.product_id)
            || self.product_title.is_empty()
            || self.product_title.len() > 512
            || self.seller_id <= 0
            || self.buyer_id <= 0
            || !(1..=100).contains(&self.quantity)
            || !(1..=MAX_AMOUNT).contains(&self.total.amount)
            || self.total.unit != "credits"
            || !matches!(self.payment_method.as_str(), "balance" | "seller_epay")
        {
            return Err(Error::Invalid);
        }
        Ok(QuoteBasis {
            product_id: self.product_id.clone(),
            product_title: self.product_title.clone(),
            seller_id: self.seller_id,
            buyer_id: self.buyer_id,
            quantity: self.quantity,
            total: self.total.clone(),
            payment_method: self.payment_method.clone(),
        })
    }
    fn parse(bytes: &[u8], complete: bool) -> Result<Self> {
        if bytes.len() > 16 * 1024 {
            return Err(Error::Invalid);
        }
        let order: Self = serde_json::from_slice(bytes).map_err(|_| Error::Invalid)?;
        order.basis()?;
        if complete
            && (!hash_id(&order.id)
                || !hash_id(&order.quote_reference)
                || order.created_at <= 0
                || order.fee_amount < 0
                || order.fee_amount > order.total.amount
                || order.seller_amount != order.total.amount - order.fee_amount)
        {
            return Err(Error::Invalid);
        }
        Ok(order)
    }
}
#[derive(Serialize)]
pub struct Quote {
    pub fee_amount: i64,
    pub seller_amount: i64,
    pub reference: String,
    pub expires_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider_amount_minor: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider_currency: Option<String>,
}
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct PaymentReceipt {
    pub order_id: String,
    pub amount: i64,
    pub unit: String,
    pub outcome: String,
    pub reference: String,
    pub command_hash: String,
    pub fee_amount: i64,
    pub seller_amount: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub checkout_url: String,
}
#[derive(Clone)]
pub struct GitStore {
    commerce: CommerceStore,
    policy: Arc<Policy>,
    new_orders_retired: bool,
    credential_key: Arc<Zeroizing<[u8; 32]>>,
}
fn personal(id: i64) -> Account {
    Account {
        kind: AccountKind::Personal,
        id,
    }
}
fn fee(amount: i64, basis_points: i64) -> Result<i64> {
    if !(1..=MAX_AMOUNT).contains(&amount) || !(0..=10_000).contains(&basis_points) {
        return Err(Error::Invalid);
    }
    i64::try_from(i128::from(amount) * i128::from(basis_points) / 10_000)
        .map_err(|_| Error::Invalid)
}
fn random_id() -> Result<String> {
    let mut random = [0_u8; 32];
    SysRng
        .try_fill_bytes(&mut random)
        .map_err(|_| Error::Storage)?;
    Ok(hex(random))
}
async fn actor(tx: &mut Transaction<'_, Postgres>, secret: &str) -> Result<Principal> {
    let actor = crate::identity::authorize_in_transaction(tx, secret).await?;
    if actor.credential_kind != CredentialKind::Session {
        return Err(Error::Forbidden);
    }
    Ok(actor)
}
async fn lock(tx: &mut Transaction<'_, Postgres>, key: &str) -> Result<()> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
        .bind(format!("gitstore:{key}"))
        .execute(&mut **tx)
        .await?;
    Ok(())
}
async fn open_wallet(tx: &mut Transaction<'_, Postgres>, account: i64) -> Result<()> {
    let _: Json<Wallet> = sqlx::query_scalar("SELECT core_billing.open_ledger_wallet($1)")
        .bind(account)
        .fetch_one(&mut **tx)
        .await?;
    Ok(())
}
async fn post(
    tx: &mut Transaction<'_, Postgres>,
    key: String,
    user: i64,
    action: Action,
) -> Result<Outcome> {
    let request = LedgerRequest {
        scope: SCOPE.into(),
        operation_key: key,
        actor_user_id: Some(user),
        reason: "Git store frozen order".into(),
        action,
    };
    request.validate().map_err(|_| Error::Invalid)?;
    let Json(outcome) = sqlx::query_scalar("SELECT core_billing.post_ledger($1)")
        .bind(Json(request))
        .fetch_one(&mut **tx)
        .await?;
    Ok(outcome)
}
impl GitStore {
    pub fn new(pool: PgPool, policy: Policy, credential_key: Vec<u8>) -> Result<Self> {
        let raw = Zeroizing::new(credential_key);
        policy.validate()?;
        if raw.len() != 32 || raw.iter().all(|byte| *byte == 0) {
            return Err(Error::Invalid);
        }
        let mut key = Zeroizing::new([0_u8; 32]);
        hkdf::Hkdf::<Sha256>::new(Some(b"lmm-core-gitstore-merchant-v1"), &raw)
            .expand(b"aes-256-gcm", &mut *key)
            .map_err(|_| Error::Storage)?;
        Ok(Self {
            commerce: CommerceStore::from_pool(pool).with_service_principal("gitstore")?,
            policy: Arc::new(policy),
            new_orders_retired: false,
            credential_key: Arc::new(key),
        })
    }
    /// Preserve historical reconciliation without admitting new Git Store orders.
    pub fn retire_new_orders(mut self) -> Self {
        self.new_orders_retired = true;
        self
    }
    pub async fn check_runtime(&self) -> Result<()> {
        let complete: bool = sqlx::query_scalar(
            "SELECT has_schema_privilege('core_gitstore','USAGE')
             AND NOT has_schema_privilege('core_gitstore','CREATE')
             AND has_schema_privilege('core_charging','USAGE')
             AND NOT EXISTS (SELECT FROM (VALUES ('budgets'),('requests'),('external_consumption'),('budget_opening_consumption')) t(name)
               WHERE NOT has_table_privilege('core_charging.'||t.name,'SELECT'))
             AND has_table_privilege('core_charging.external_consumption','INSERT')
             AND has_column_privilege('core_charging.external_consumption','refunded','UPDATE')
             AND has_function_privilege('core_charging.period_window(text,bigint,bigint,bigint)','EXECUTE')
             AND has_function_privilege('core_charging.committed_credits(text,bigint,bigint,bigint)','EXECUTE')
             AND has_schema_privilege('core_billing','USAGE')
             AND has_function_privilege('core_billing.open_ledger_wallet(bigint)','EXECUTE')
             AND has_function_privilege('core_billing.post_ledger(jsonb)','EXECUTE')
             AND NOT EXISTS (SELECT FROM (VALUES ('quotes'),('merchant_versions'),('merchant_heads'),('orders'),('payment_bases'),('rejections')) t(name)
               CROSS JOIN (VALUES ('SELECT'),('INSERT')) p(privilege)
               WHERE NOT has_table_privilege('core_gitstore.'||t.name,p.privilege))
             AND has_column_privilege('core_gitstore.merchant_heads','revision','UPDATE')
             AND has_column_privilege('core_gitstore.merchant_heads','config_revision','UPDATE')
             AND has_column_privilege('core_gitstore.merchant_heads','enabled','UPDATE')
             AND has_column_privilege('core_gitstore.orders','state','UPDATE')
             AND has_column_privilege('core_gitstore.orders','payment_receipt','UPDATE')
             AND has_column_privilege('core_gitstore.orders','settlement_receipt','UPDATE')
             AND has_column_privilege('core_gitstore.orders','delivery_reference','UPDATE')
             AND NOT EXISTS (
               SELECT FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
               WHERE n.nspname='core_gitstore' AND c.relkind='r'
                 AND has_table_privilege(c.oid,'DELETE,TRUNCATE,TRIGGER,REFERENCES,MAINTAIN'))
             AND NOT EXISTS (
               SELECT FROM pg_attribute a JOIN pg_class c ON c.oid=a.attrelid
               JOIN pg_namespace n ON n.oid=c.relnamespace
               WHERE n.nspname='core_gitstore' AND a.attnum>0 AND NOT a.attisdropped
                 AND has_column_privilege(c.oid,a.attname,'UPDATE')
                 AND NOT ((c.relname='merchant_heads' AND a.attname IN('revision','config_revision','enabled'))
                     OR (c.relname='orders' AND a.attname IN('state','payment_receipt','settlement_receipt','delivery_reference'))))
             AND NOT has_table_privilege('core_meta.git_store_upgrades','SELECT,INSERT,UPDATE,DELETE,TRUNCATE,REFERENCES,TRIGGER,MAINTAIN')",
        ).fetch_one(&self.commerce.pool).await?;
        if !complete {
            return Err(Error::Forbidden);
        }
        Ok(())
    }
    pub async fn quote(&self, secret: &str, bytes: &[u8]) -> Result<Quote> {
        let order = FrozenOrder::parse(bytes, false)?;
        let mut tx = self.commerce.begin().await?;
        let actor = actor(&mut tx, secret).await?;
        if actor.user_id != order.buyer_id {
            return Err(Error::Forbidden);
        }
        if self.new_orders_retired {
            return Err(Error::Forbidden);
        }
        crate::identity::reject_marked_new_action(
            &mut tx,
            actor.user_id,
            crate::identity::NewResourceAction::CommercePayment,
        )
        .await?;
        let buyer = native(&mut tx, personal(order.buyer_id), true).await?;
        let seller = native(&mut tx, personal(order.seller_id), true).await?;
        let platform = native(&mut tx, self.policy.platform_account, true).await?;
        let fee_amount = fee(order.total.amount, self.policy.fee_basis_points)?;
        let (merchant_revision, quoted_minor) = if order.payment_method == "seller_epay" {
            let merchant = self
                .active_merchant(&mut tx, seller, order.total.amount)
                .await?;
            (
                Some(merchant.revision),
                Some(merchant.quoted_minor(order.total.amount)?),
            )
        } else {
            (None, None)
        };
        let now: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                .fetch_one(&mut *tx)
                .await?;
        let quote = Quote {
            fee_amount,
            seller_amount: order.total.amount - fee_amount,
            reference: random_id()?,
            expires_at: now + 300,
            provider_amount_minor: quoted_minor,
            provider_currency: quoted_minor.map(|_| "CNY".into()),
        };
        sqlx::query("INSERT INTO core_gitstore.quotes(id,basis,buyer_account_id,seller_account_id,platform_account_id,fee_basis_points,fee_credits,seller_credits,merchant_revision,quoted_minor,expires_at) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)")
            .bind(&quote.reference).bind(Json(order.basis()?)).bind(buyer).bind(seller).bind(platform)
            .bind(self.policy.fee_basis_points).bind(fee_amount).bind(quote.seller_amount)
            .bind(merchant_revision).bind(quoted_minor).bind(quote.expires_at).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(quote)
    }
    pub async fn authorize(&self, secret: &str, bytes: &[u8]) -> Result<PaymentReceipt> {
        let order = FrozenOrder::parse(bytes, true)?;
        for attempt in 0..4 {
            match self.authorize_once(secret, &order, bytes).await {
                Err(Error::Retry) if attempt < 3 => tokio::task::yield_now().await,
                Err(
                    Error::Forbidden
                    | Error::Missing
                    | Error::Conflict
                    | Error::Invalid
                    | Error::Pending,
                ) => {
                    // These transactions rolled back before acceptance. Persist
                    // a fixed rejection so the Git owner can release inventory.
                    // A conflicting already accepted command is rechecked below
                    // and can never be overwritten by this path.
                    return self.reject_unfunded(secret, &order, bytes).await;
                }
                result => return result,
            }
        }
        Err(Error::Pending)
    }
    async fn reject_unfunded(
        &self,
        secret: &str,
        order: &FrozenOrder,
        bytes: &[u8],
    ) -> Result<PaymentReceipt> {
        let mut tx = self.commerce.begin().await?;
        let user = actor(&mut tx, secret).await?;
        if user.user_id != order.buyer_id {
            return Err(Error::Forbidden);
        }
        lock(&mut tx, &order.id).await?;
        if let Some(prior) = self.prior(&mut tx, order, bytes).await? {
            tx.commit().await?;
            return Ok(prior);
        }
        let receipt = PaymentReceipt {
            order_id: order.id.clone(),
            amount: order.total.amount,
            unit: "credits".into(),
            outcome: "rejected".into(),
            reference: format!("gitstore:rejected:{}", order.id),
            command_hash: hex(Sha256::digest(bytes)),
            fee_amount: order.fee_amount,
            seller_amount: order.seller_amount,
            checkout_url: String::new(),
        };
        sqlx::query("INSERT INTO core_gitstore.rejections(id,command,command_sha256,receipt) VALUES($1,$2,$3,$4)")
            .bind(&order.id).bind(Json(order)).bind(Sha256::digest(bytes).to_vec())
            .bind(Json(&receipt)).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(receipt)
    }
    async fn authorize_once(
        &self,
        secret: &str,
        order: &FrozenOrder,
        bytes: &[u8],
    ) -> Result<PaymentReceipt> {
        let mut tx = self.commerce.begin().await?;
        let actor = actor(&mut tx, secret).await?;
        if actor.user_id != order.buyer_id {
            return Err(Error::Forbidden);
        }
        lock(&mut tx, &order.id).await?;
        if let Some(receipt) = self.prior(&mut tx, order, bytes).await? {
            tx.commit().await?;
            return Ok(receipt);
        }
        // An accepted payment (including an external pending payment) must be
        // replayed above. An unaccepted order may only get a durable rejection
        // so the Git inventory owner can release its reservation.
        if self.new_orders_retired {
            return Err(Error::Forbidden);
        }
        crate::identity::reject_marked_new_action(
            &mut tx,
            actor.user_id,
            crate::identity::NewResourceAction::CommercePayment,
        )
        .await?;
        let buyer = native(&mut tx, personal(order.buyer_id), true).await?;
        let seller = native(&mut tx, personal(order.seller_id), true).await?;
        // Quotes are immutable, including against deletion. The order advisory
        // lock serializes acceptance; mutable merchant authority has its own
        // locks. A plain SELECT needs no quote UPDATE rights.
        let q = sqlx::query("SELECT * FROM core_gitstore.quotes WHERE id=$1 AND expires_at>extract(epoch FROM clock_timestamp())::bigint")
            .bind(&order.quote_reference).fetch_optional(&mut *tx).await?.ok_or(Error::Conflict)?;
        let Json(basis): Json<QuoteBasis> = q.try_get("basis")?;
        if basis != order.basis()?
            || q.try_get::<i64, _>("buyer_account_id")? != buyer
            || q.try_get::<i64, _>("seller_account_id")? != seller
            || q.try_get::<i64, _>("fee_credits")? != order.fee_amount
            || q.try_get::<i64, _>("seller_credits")? != order.seller_amount
        {
            return Err(Error::Conflict);
        }
        let external = order.payment_method == "seller_epay";
        let platform: i64 = q.try_get("platform_account_id")?;
        let (payer, amount, budget_user) = if external {
            lock(&mut tx, &format!("merchant:{seller}")).await?;
            let merchant = self
                .active_merchant(&mut tx, seller, order.total.amount)
                .await?;
            if Some(merchant.revision) != q.try_get::<Option<i64>, _>("merchant_revision")?
                || merchant.public.accepted_fee_basis_points
                    != q.try_get::<i64, _>("fee_basis_points")?
            {
                return Err(Error::Conflict);
            }
            let pending: i64 = sqlx::query_scalar("SELECT count(*) FROM core_gitstore.orders WHERE seller_account_id=$1 AND payment_method='seller_epay' AND state='pending'")
                .bind(seller).fetch_one(&mut *tx).await?;
            if pending >= MAX_PENDING_EXTERNAL {
                return Err(Error::Pending);
            }
            (seller, order.fee_amount, order.seller_id)
        } else {
            (buyer, order.total.amount, actor.user_id)
        };
        // Historical wallets acquire sales buckets lazily. Use the same owner
        // order as the ledger, including when economic parties share an account.
        for account in [buyer, seller, platform]
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>()
        {
            open_wallet(&mut tx, account).await?;
        }
        sqlx::query("SAVEPOINT gitstore_payment")
            .execute(&mut *tx)
            .await?;
        let mut rejected = false;
        if !external {
            let now: i64 =
                sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                    .fetch_one(&mut *tx)
                    .await?;
            sqlx::query("INSERT INTO core_charging.external_consumption(id,domain,actor_user_id,key_id,payer_account_id,authorized_at,amount_credits) VALUES($1,'commerce',$2,$3,$4,$5,$6)")
                .bind(format!("gitstore:{}",order.id)).bind(actor.user_id).bind(actor.credential_id)
                .bind(buyer).bind(now).bind(amount).execute(&mut *tx).await?;
            match charging::external_budgets(&mut tx, &format!("gitstore:{}", order.id)).await {
                Ok(()) => {}
                Err(charging::Error::BudgetExceeded) => rejected = true,
                Err(charging::Error::Retry | charging::Error::Conflict) => {
                    return Err(Error::Retry);
                }
                Err(_) => return Err(Error::Storage),
            }
        }
        let reserve = if !rejected && amount > 0 {
            match post(
                &mut tx,
                format!("pay:{}", order.id),
                budget_user,
                Action::Reserve {
                    account_id: payer,
                    amount_units: Credits::try_from(amount).map_err(|_| Error::Invalid)?,
                },
            )
            .await?
            {
                Outcome::Posted { journal_id, .. } => Some(journal_id),
                Outcome::Rejected { .. } => {
                    rejected = true;
                    None
                }
            }
        } else {
            None
        };
        if rejected {
            sqlx::query("ROLLBACK TO SAVEPOINT gitstore_payment")
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query("RELEASE SAVEPOINT gitstore_payment")
            .execute(&mut *tx)
            .await?;
        let receipt = PaymentReceipt {
            order_id: order.id.clone(),
            amount: order.total.amount,
            unit: "credits".into(),
            outcome: if rejected {
                "rejected"
            } else if external {
                "pending"
            } else {
                "succeeded"
            }
            .into(),
            reference: format!("gitstore:payment:{}", order.id),
            command_hash: hex(Sha256::digest(bytes)),
            fee_amount: order.fee_amount,
            seller_amount: order.seller_amount,
            checkout_url: String::new(),
        };
        sqlx::query("INSERT INTO core_gitstore.orders(id,command,command_sha256,quote_id,buyer_account_id,seller_account_id,platform_account_id,fee_basis_points,gross_credits,fee_credits,seller_credits,payment_method,merchant_revision,quoted_minor,state,reserve_journal_id,payment_receipt) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17)")
            .bind(&order.id).bind(Json(order)).bind(Sha256::digest(bytes).to_vec()).bind(&order.quote_reference)
            .bind(buyer).bind(seller).bind(platform).bind(q.try_get::<i64,_>("fee_basis_points")?)
            .bind(order.total.amount).bind(order.fee_amount).bind(order.seller_amount).bind(&order.payment_method)
            .bind(q.try_get::<Option<i64>,_>("merchant_revision")?).bind(q.try_get::<Option<i64>,_>("quoted_minor")?)
            .bind(if rejected{"rejected"}else if external{"pending"}else{"paid"}).bind(reserve)
            .bind(Json(&receipt)).execute(&mut *tx).await?;
        let receipt = self.checkout_receipt(&mut tx, &order.id, receipt).await?;
        tx.commit().await?;
        Ok(receipt)
    }
    async fn prior(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        order: &FrozenOrder,
        bytes: &[u8],
    ) -> Result<Option<PaymentReceipt>> {
        let row = sqlx::query("SELECT command,command_sha256,payment_receipt FROM core_gitstore.orders WHERE id=$1 UNION ALL SELECT command,command_sha256,receipt AS payment_receipt FROM core_gitstore.rejections WHERE id=$1")
            .bind(&order.id).fetch_optional(&mut **tx).await?;
        if let Some(row) = row {
            let Json(saved): Json<FrozenOrder> = row.try_get("command")?;
            if saved != *order
                || row.try_get::<Vec<u8>, _>("command_sha256")? != Sha256::digest(bytes).as_slice()
            {
                return Err(Error::Conflict);
            }
            let Json(receipt) = row.try_get("payment_receipt")?;
            return self
                .checkout_receipt(tx, &order.id, receipt)
                .await
                .map(Some);
        }
        Ok(None)
    }
    pub async fn query(&self, bytes: &[u8]) -> Result<PaymentReceipt> {
        let order = FrozenOrder::parse(bytes, true)?;
        let mut tx = self.commerce.begin().await?;
        let receipt = self
            .prior(&mut tx, &order, bytes)
            .await?
            .ok_or(Error::Missing)?;
        tx.commit().await?;
        Ok(receipt)
    }
    pub async fn complete(
        &self,
        bytes: &[u8],
        payment: &str,
        payment_hash: &str,
        delivery: &str,
    ) -> Result<PaymentReceipt> {
        let order = FrozenOrder::parse(bytes, true)?;
        if !hash_id(delivery) || !hash_id(payment_hash) {
            return Err(Error::Invalid);
        }
        for attempt in 0..4 {
            match self
                .complete_once(&order, bytes, payment, payment_hash, delivery)
                .await
            {
                Err(Error::Retry) if attempt < 3 => tokio::task::yield_now().await,
                result => return result,
            }
        }
        Err(Error::Pending)
    }
    async fn complete_once(
        &self,
        order: &FrozenOrder,
        bytes: &[u8],
        payment: &str,
        payment_hash: &str,
        delivery: &str,
    ) -> Result<PaymentReceipt> {
        let mut tx = self.commerce.begin().await?;
        lock(&mut tx, &order.id).await?;
        let accepted = self
            .prior(&mut tx, order, bytes)
            .await?
            .ok_or(Error::Missing)?;
        if accepted.outcome != "succeeded"
            || accepted.reference != payment
            || accepted.command_hash != payment_hash
        {
            return Err(Error::Conflict);
        }
        let row = sqlx::query("SELECT * FROM core_gitstore.orders WHERE id=$1 FOR UPDATE")
            .bind(&order.id)
            .fetch_one(&mut *tx)
            .await?;
        if let Some(Json(receipt)) =
            row.try_get::<Option<Json<PaymentReceipt>>, _>("settlement_receipt")?
        {
            if row
                .try_get::<Option<String>, _>("delivery_reference")?
                .as_deref()
                != Some(delivery)
            {
                return Err(Error::Conflict);
            }
            tx.commit().await?;
            return Ok(receipt);
        }
        if row.try_get::<String, _>("state")? != "paid" {
            return Err(Error::Conflict);
        }
        let external = order.payment_method == "seller_epay";
        let amount = if external {
            order.fee_amount
        } else {
            order.total.amount
        };
        let journal = if amount > 0 {
            let reserve = row
                .try_get::<Option<i64>, _>("reserve_journal_id")?
                .ok_or(Error::Conflict)?;
            match post(
                &mut tx,
                format!("settle:{}", order.id),
                order.buyer_id,
                Action::SplitCommerceCapture {
                    reservation_journal_id: reserve,
                    seller_account_id: row.try_get("seller_account_id")?,
                    platform_account_id: row.try_get("platform_account_id")?,
                    amount_units: Credits::try_from(amount).map_err(|_| Error::Invalid)?,
                    fee_basis_points: if external {
                        10_000
                    } else {
                        row.try_get("fee_basis_points")?
                    },
                },
            )
            .await?
            {
                Outcome::Posted { journal_id, .. } => Some(journal_id),
                Outcome::Rejected { .. } => return Err(Error::Pending),
            }
        } else {
            None
        };
        let receipt = PaymentReceipt {
            reference: journal
                .map(|j| format!("gitstore:journal:{j}"))
                .unwrap_or_else(|| format!("gitstore:zero-fee:{}", order.id)),
            checkout_url: String::new(),
            ..accepted
        };
        sqlx::query("UPDATE core_gitstore.orders SET state='settled',settlement_receipt=$2,delivery_reference=$3 WHERE id=$1")
            .bind(&order.id).bind(Json(&receipt)).bind(delivery).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(receipt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fee_floor_preserves_exact_gross_and_bounds_overflow() {
        assert_eq!(fee(101, 500).unwrap(), 5);
        assert_eq!(fee(MAX_AMOUNT, 10_000).unwrap(), MAX_AMOUNT);
        assert_eq!(fee(1, 500).unwrap(), 0);
        for (amount, bps) in [(0, 500), (-1, 500), (1, -1), (1, 10_001), (i64::MAX, 500)] {
            assert!(fee(amount, bps).is_err());
        }
    }
}
