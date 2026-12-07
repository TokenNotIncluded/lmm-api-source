use super::*;
use crate::payments::git_store_epay::{EpayTerms, MerchantEpay};
use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use zeroize::Zeroize;

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub platform_account: Account,
    pub fee_basis_points: i64,
    pub epay_notify_url: String,
    pub epay_return_url: String,
}
fn https(value: &str) -> bool {
    value.len() <= 2048
        && reqwest::Url::parse(value).is_ok_and(|url| {
            url.scheme() == "https"
                && url.host_str().is_some()
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
        })
}
impl Policy {
    pub(super) fn validate(&self) -> Result<()> {
        if !self.platform_account.is_valid()
            || !(0..=10_000).contains(&self.fee_basis_points)
            || !https(&self.epay_notify_url)
            || !https(&self.epay_return_url)
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Terms {
    epay: EpayTerms,
    max_order_credits: i64,
    accepted_fee_basis_points: i64,
    author_user_id: i64,
    author_generation: i64,
}
#[derive(Serialize)]
pub struct MerchantPublic {
    pub revision: i64,
    pub enabled: bool,
    pub merchant_id: String,
    pub endpoint: String,
    pub payment_type: String,
    pub currency: String,
    pub credits_per_minor: i64,
    pub max_order_credits: i64,
    pub key_configured: bool,
    pub fee_authorized: bool,
    pub fee_basis_points: i64,
    pub payment_method: &'static str,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MerchantUpdate {
    expected_revision: i64,
    enabled: bool,
    #[serde(default)]
    merchant_id: String,
    #[serde(default)]
    endpoint: String,
    #[serde(default)]
    payment_type: String,
    #[serde(default)]
    currency: String,
    #[serde(default)]
    credits_per_minor: i64,
    #[serde(default)]
    max_order_credits: i64,
    #[serde(default)]
    secret_key: String,
    #[serde(default)]
    authorize_fee: bool,
    #[serde(default)]
    accepted_fee_basis_points: i64,
}
impl Drop for MerchantUpdate {
    fn drop(&mut self) {
        self.secret_key.zeroize();
    }
}
pub(super) struct ActiveMerchant {
    pub revision: i64,
    pub public: ActiveTerms,
}
pub(super) struct ActiveTerms {
    pub accepted_fee_basis_points: i64,
    pub credits_per_minor: i64,
}
impl ActiveMerchant {
    pub(super) fn quoted_minor(&self, amount: i64) -> Result<i64> {
        let rate = self.public.credits_per_minor;
        let minor = i64::try_from((i128::from(amount) + i128::from(rate) - 1) / i128::from(rate))
            .map_err(|_| Error::Invalid)?;
        if minor <= 0 {
            return Err(Error::Invalid);
        }
        Ok(minor)
    }
}
fn aad(seller: i64, revision: i64) -> Vec<u8> {
    let mut value = b"lmm-core-gitstore-merchant-secret-v1\0".to_vec();
    value.extend_from_slice(&seller.to_be_bytes());
    value.extend_from_slice(&revision.to_be_bytes());
    value
}
impl GitStore {
    fn encrypt_secret(&self, seller: i64, revision: i64, secret: &str) -> Result<Vec<u8>> {
        let mut nonce = [0_u8; 12];
        SysRng
            .try_fill_bytes(&mut nonce)
            .map_err(|_| Error::Storage)?;
        let cipher =
            Aes256Gcm::new_from_slice(&**self.credential_key).map_err(|_| Error::Storage)?;
        let encrypted = cipher
            .encrypt(
                <&Nonce<_>>::try_from(nonce.as_slice()).map_err(|_| Error::Storage)?,
                Payload {
                    msg: secret.as_bytes(),
                    aad: &aad(seller, revision),
                },
            )
            .map_err(|_| Error::Storage)?;
        let mut bytes = nonce.to_vec();
        bytes.extend_from_slice(&encrypted);
        Ok(bytes)
    }
    fn decrypt_secret(
        &self,
        seller: i64,
        revision: i64,
        bytes: &[u8],
    ) -> Result<Zeroizing<String>> {
        if !(12 + 16 + 16..=12 + 16 + 4096).contains(&bytes.len()) {
            return Err(Error::Storage);
        }
        let cipher =
            Aes256Gcm::new_from_slice(&**self.credential_key).map_err(|_| Error::Storage)?;
        let decrypted = Zeroizing::new(
            cipher
                .decrypt(
                    <&Nonce<_>>::try_from(&bytes[..12]).map_err(|_| Error::Storage)?,
                    Payload {
                        msg: &bytes[12..],
                        aad: &aad(seller, revision),
                    },
                )
                .map_err(|_| Error::Storage)?,
        );
        let text = std::str::from_utf8(&decrypted).map_err(|_| Error::Storage)?;
        Ok(Zeroizing::new(text.to_owned()))
    }
    async fn merchant_provider(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        seller: i64,
        revision: i64,
    ) -> Result<MerchantEpay> {
        let row = sqlx::query("SELECT public_config,encrypted_secret FROM core_gitstore.merchant_versions WHERE seller_account_id=$1 AND revision=$2")
            .bind(seller).bind(revision).fetch_optional(&mut **tx).await?.ok_or(Error::Missing)?;
        let Json(terms): Json<Terms> = row.try_get("public_config")?;
        let secret = self.decrypt_secret(
            seller,
            revision,
            &row.try_get::<Vec<u8>, _>("encrypted_secret")?,
        )?;
        MerchantEpay::new(&terms.epay, &secret).map_err(|_| Error::Storage)
    }
    pub(super) async fn active_merchant(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        seller: i64,
        gross: i64,
    ) -> Result<ActiveMerchant> {
        let row = sqlx::query("SELECT h.config_revision,v.public_config,u.id AS user_id,u.auth_version FROM core_gitstore.merchant_heads h JOIN core_gitstore.merchant_versions v ON v.seller_account_id=h.seller_account_id AND v.revision=h.config_revision JOIN core_identity.users u ON u.personal_account_id=h.seller_account_id JOIN core_identity.accounts a ON a.id=h.seller_account_id WHERE h.seller_account_id=$1 AND h.enabled AND u.active AND a.active FOR SHARE OF h,u,a")
            .bind(seller).fetch_optional(&mut **tx).await?.ok_or(Error::Forbidden)?;
        let Json(terms): Json<Terms> = row.try_get("public_config")?;
        if terms.accepted_fee_basis_points != self.policy.fee_basis_points
            || gross > terms.max_order_credits
            || terms.author_user_id != row.try_get::<i64, _>("user_id")?
            || terms.author_generation != row.try_get::<i64, _>("auth_version")?
        {
            return Err(Error::Forbidden);
        }
        crate::identity::reject_marked_new_action(
            tx,
            terms.author_user_id,
            crate::identity::NewResourceAction::CommercePayment,
        )
        .await?;
        let revision = row.try_get("config_revision")?;
        // A complete enabled configuration must still be decryptable; failed
        // credentials never appear as an available checkout method.
        let _provider = self.merchant_provider(tx, seller, revision).await?;
        Ok(ActiveMerchant {
            revision,
            public: ActiveTerms {
                accepted_fee_basis_points: terms.accepted_fee_basis_points,
                credits_per_minor: terms.epay.credits_per_minor,
            },
        })
    }
    pub async fn merchant(&self, secret: &str) -> Result<MerchantPublic> {
        let mut tx = self.commerce.begin().await?;
        let user = actor(&mut tx, secret).await?;
        let seller = native(&mut tx, personal(user.user_id), true).await?;
        let result = self
            .merchant_projection(&mut tx, seller, user.credential_generation())
            .await?;
        tx.commit().await?;
        Ok(result)
    }
    async fn merchant_projection(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        seller: i64,
        generation: i64,
    ) -> Result<MerchantPublic> {
        let row = sqlx::query("SELECT h.revision,h.enabled,v.public_config,octet_length(v.encrypted_secret)>28 AS key_configured FROM core_gitstore.merchant_heads h JOIN core_gitstore.merchant_versions v ON v.seller_account_id=h.seller_account_id AND v.revision=h.config_revision WHERE h.seller_account_id=$1")
            .bind(seller).fetch_optional(&mut **tx).await?;
        if let Some(row) = row {
            let Json(terms): Json<Terms> = row.try_get("public_config")?;
            Ok(MerchantPublic {
                revision: row.try_get("revision")?,
                enabled: row.try_get("enabled")?,
                merchant_id: terms.epay.merchant_id,
                endpoint: terms.epay.endpoint,
                payment_type: terms.epay.payment_type,
                currency: terms.epay.currency,
                credits_per_minor: terms.epay.credits_per_minor,
                max_order_credits: terms.max_order_credits,
                key_configured: row.try_get("key_configured")?,
                fee_authorized: terms.accepted_fee_basis_points == self.policy.fee_basis_points
                    && terms.author_generation == generation,
                fee_basis_points: self.policy.fee_basis_points,
                payment_method: "seller_epay",
            })
        } else {
            Ok(MerchantPublic {
                revision: 0,
                enabled: false,
                merchant_id: String::new(),
                endpoint: String::new(),
                payment_type: "alipay".into(),
                currency: "CNY".into(),
                credits_per_minor: 0,
                max_order_credits: 0,
                key_configured: false,
                fee_authorized: false,
                fee_basis_points: self.policy.fee_basis_points,
                payment_method: "seller_epay",
            })
        }
    }
    pub async fn configure_merchant(&self, secret: &str, bytes: &[u8]) -> Result<MerchantPublic> {
        if bytes.len() > 16 * 1024 {
            return Err(Error::Invalid);
        }
        let mut input: MerchantUpdate =
            serde_json::from_slice(bytes).map_err(|_| Error::Invalid)?;
        if input.expected_revision < 0 {
            return Err(Error::Invalid);
        }
        let mut tx = self.commerce.begin().await?;
        let user = actor(&mut tx, secret).await?;
        let seller = native(&mut tx, personal(user.user_id), true).await?;
        lock(&mut tx, &format!("merchant:{seller}")).await?;
        let head = sqlx::query("SELECT revision,config_revision FROM core_gitstore.merchant_heads WHERE seller_account_id=$1 FOR UPDATE")
            .bind(seller).fetch_optional(&mut *tx).await?;
        let revision = head
            .as_ref()
            .map(|r| r.try_get::<i64, _>("revision"))
            .transpose()?
            .unwrap_or(0);
        if revision != input.expected_revision {
            return Err(Error::Conflict);
        }
        if !input.enabled {
            if revision > 0 {
                sqlx::query("UPDATE core_gitstore.merchant_heads SET revision=revision+1,enabled=FALSE WHERE seller_account_id=$1")
                    .bind(seller).execute(&mut *tx).await?;
            }
        } else {
            crate::identity::reject_marked_new_action(
                &mut tx,
                user.user_id,
                crate::identity::NewResourceAction::CommercePayment,
            )
            .await?;
            if !input.authorize_fee
                || input.accepted_fee_basis_points != self.policy.fee_basis_points
                || !(1..=MAX_AMOUNT).contains(&input.max_order_credits)
                || !(1..=1_000_000_000).contains(&input.credits_per_minor)
                || input.currency != "CNY"
                || !matches!(input.payment_type.as_str(), "alipay" | "wxpay" | "qqpay")
                || !https(&input.endpoint)
            {
                return Err(Error::Invalid);
            }
            let new_revision = revision.checked_add(1).ok_or(Error::Invalid)?;
            let key = if input.secret_key.is_empty() {
                let current = head
                    .as_ref()
                    .ok_or(Error::Invalid)?
                    .try_get::<i64, _>("config_revision")?;
                let encrypted: Vec<u8> = sqlx::query_scalar("SELECT encrypted_secret FROM core_gitstore.merchant_versions WHERE seller_account_id=$1 AND revision=$2")
                    .bind(seller).bind(current).fetch_one(&mut *tx).await?;
                self.decrypt_secret(seller, current, &encrypted)?
            } else {
                Zeroizing::new(std::mem::take(&mut input.secret_key))
            };
            let max_minor = i64::try_from(
                (i128::from(input.max_order_credits) + i128::from(input.credits_per_minor) - 1)
                    / i128::from(input.credits_per_minor),
            )
            .map_err(|_| Error::Invalid)?;
            let terms = Terms {
                epay: EpayTerms {
                    merchant_id: input.merchant_id.clone(),
                    endpoint: input.endpoint.clone(),
                    payment_type: input.payment_type.clone(),
                    currency: input.currency.clone(),
                    credits_per_minor: input.credits_per_minor,
                    max_amount_minor: max_minor,
                    notify_url: self.policy.epay_notify_url.clone(),
                    return_url: self.policy.epay_return_url.clone(),
                },
                max_order_credits: input.max_order_credits,
                accepted_fee_basis_points: input.accepted_fee_basis_points,
                author_user_id: user.user_id,
                author_generation: user.credential_generation(),
            };
            let _provider = MerchantEpay::new(&terms.epay, &key).map_err(|_| Error::Invalid)?;
            let encrypted = self.encrypt_secret(seller, new_revision, &key)?;
            sqlx::query("INSERT INTO core_gitstore.merchant_versions(seller_account_id,revision,public_config,encrypted_secret) VALUES($1,$2,$3,$4)")
                .bind(seller).bind(new_revision).bind(Json(terms)).bind(encrypted).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO core_gitstore.merchant_heads(seller_account_id,revision,config_revision,enabled) VALUES($1,$2,$2,TRUE) ON CONFLICT(seller_account_id) DO UPDATE SET revision=excluded.revision,config_revision=excluded.config_revision,enabled=TRUE")
                .bind(seller).bind(new_revision).execute(&mut *tx).await?;
        }
        let result = self
            .merchant_projection(&mut tx, seller, user.credential_generation())
            .await?;
        tx.commit().await?;
        Ok(result)
    }
    pub async fn payment_methods(&self, secret: &str, seller_id: i64) -> Result<serde_json::Value> {
        let mut tx = self.commerce.begin().await?;
        let _user = actor(&mut tx, secret).await?;
        let seller = native(&mut tx, personal(seller_id), true).await?;
        let mut methods =
            vec![serde_json::json!({"id":"balance","label":"Account balance","kind":"balance"})];
        match self.active_merchant(&mut tx, seller, 1).await {
            Ok(_) => methods.push(
                serde_json::json!({"id":"seller_epay","label":"Seller payment","kind":"seller"}),
            ),
            Err(Error::Forbidden | Error::Missing) => {}
            Err(error) => return Err(error),
        }
        tx.commit().await?;
        Ok(serde_json::json!({"payment_methods":methods}))
    }
    pub(super) async fn checkout_receipt(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        id: &str,
        mut receipt: PaymentReceipt,
    ) -> Result<PaymentReceipt> {
        if receipt.outcome != "pending" {
            return Ok(receipt);
        }
        let row = sqlx::query("SELECT seller_account_id,merchant_revision,quoted_minor FROM core_gitstore.orders WHERE id=$1 AND payment_method='seller_epay'")
            .bind(id).fetch_optional(&mut **tx).await?.ok_or(Error::Conflict)?;
        let provider = self
            .merchant_provider(
                tx,
                row.try_get("seller_account_id")?,
                row.try_get("merchant_revision")?,
            )
            .await?;
        receipt.checkout_url = provider
            .checkout(&format!("gitstore_{id}"), row.try_get("quoted_minor")?)
            .map_err(|_| Error::Storage)?;
        Ok(receipt)
    }
    pub async fn admit_epay(
        &self,
        id: &str,
        payload: &[u8],
        signature: &[u8],
    ) -> Result<PaymentReceipt> {
        if !hash_id(id)
            || payload.is_empty()
            || payload.len() > 32768
            || signature.is_empty()
            || signature.len() > 2048
        {
            return Err(Error::Invalid);
        }
        for attempt in 0..4 {
            match self.admit_epay_once(id, payload, signature).await {
                Err(Error::Retry) if attempt < 3 => tokio::task::yield_now().await,
                result => return result,
            }
        }
        Err(Error::Pending)
    }
    async fn admit_epay_once(
        &self,
        id: &str,
        payload: &[u8],
        signature: &[u8],
    ) -> Result<PaymentReceipt> {
        let mut tx = self.commerce.begin().await?;
        lock(&mut tx, id).await?;
        let row=sqlx::query("SELECT * FROM core_gitstore.orders WHERE id=$1 AND payment_method='seller_epay' FOR UPDATE")
            .bind(id).fetch_optional(&mut *tx).await?.ok_or(Error::Missing)?;
        if row.try_get::<String, _>("state")? == "rejected" {
            return Err(Error::Conflict);
        }
        let provider = self
            .merchant_provider(
                &mut tx,
                row.try_get("seller_account_id")?,
                row.try_get("merchant_revision")?,
            )
            .await?;
        let proof = provider
            .verify(
                &format!("gitstore_{id}"),
                row.try_get("quoted_minor")?,
                payload,
                signature,
            )
            .map_err(|_| Error::Forbidden)?;
        let prior =
            sqlx::query("SELECT facts_sha256 FROM core_gitstore.payment_bases WHERE order_id=$1")
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?;
        if let Some(prior) = prior {
            if prior.try_get::<Vec<u8>, _>("facts_sha256")? != proof.facts_sha256 {
                return Err(Error::Conflict);
            }
        } else {
            if row.try_get::<String, _>("state")? != "pending" {
                return Err(Error::Conflict);
            }
            sqlx::query("INSERT INTO core_gitstore.payment_bases(order_id,provider_endpoint,merchant_id,provider_payment_id,charged_minor,currency,facts_sha256,signed_payload,signature) VALUES($1,$2,$3,$4,$5,'CNY',$6,$7,$8)")
                .bind(id).bind(proof.provider_endpoint).bind(proof.merchant_id).bind(proof.payment_id).bind(proof.amount_minor)
                .bind(proof.facts_sha256).bind(payload).bind(signature).execute(&mut *tx).await?;
            let Json(mut receipt): Json<PaymentReceipt> = row.try_get("payment_receipt")?;
            receipt.outcome = "succeeded".into();
            receipt.checkout_url.clear();
            sqlx::query(
                "UPDATE core_gitstore.orders SET state='paid',payment_receipt=$2 WHERE id=$1",
            )
            .bind(id)
            .bind(Json(&receipt))
            .execute(&mut *tx)
            .await?;
        }
        let Json(receipt) =
            sqlx::query_scalar("SELECT payment_receipt FROM core_gitstore.orders WHERE id=$1")
                .bind(id)
                .fetch_one(&mut *tx)
                .await?;
        tx.commit().await?;
        Ok(receipt)
    }
}
