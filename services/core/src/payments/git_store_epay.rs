//! Narrow goods use of the existing EPay signer/verifier. No top-up credit.
use super::{Channel, Error, ProviderVerification, Result, providers, stripe::EventKind};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroize;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EpayTerms {
    pub merchant_id: String,
    pub endpoint: String,
    pub payment_type: String,
    pub currency: String,
    pub credits_per_minor: i64,
    pub max_amount_minor: i64,
    pub notify_url: String,
    pub return_url: String,
}
pub(crate) struct MerchantEpay {
    channel: Channel,
}
// No Deserialize, Serialize or public constructor for verified facts.
pub(crate) struct VerifiedGoods {
    pub provider_endpoint: String,
    pub merchant_id: String,
    pub payment_id: String,
    pub amount_minor: i64,
    pub facts_sha256: Vec<u8>,
}
impl MerchantEpay {
    pub(crate) fn new(terms: &EpayTerms, key: &str) -> Result<Self> {
        let value = Self {
            channel: Channel {
                id: 1,
                provider: "epay".into(),
                merchant: terms.merchant_id.clone(),
                environment: "live".into(),
                currency: terms.currency.clone(),
                webhook_secrets: vec![key.into()],
                credits_per_minor: terms.credits_per_minor,
                credit_quote: None,
                max_amount_minor: terms.max_amount_minor,
                verification: ProviderVerification {
                    payment_type: terms.payment_type.clone(),
                    endpoint: terms.endpoint.clone(),
                    notify_url: terms.notify_url.clone(),
                    return_url: terms.return_url.clone(),
                    ..Default::default()
                },
            },
        };
        if value.channel.currency != "CNY" || !value.channel.validate() {
            return Err(Error::Invalid);
        }
        Ok(value)
    }
    pub(crate) fn checkout(&self, order: &str, amount: i64) -> Result<String> {
        providers::epay_checkout_named(&self.channel, order, amount, "Git store order")
    }
    pub(crate) fn verify(
        &self,
        order: &str,
        amount: i64,
        payload: &[u8],
        signature: &[u8],
    ) -> Result<VerifiedGoods> {
        if payload.is_empty()
            || payload.len() > 32768
            || signature.is_empty()
            || signature.len() > 2048
        {
            return Err(Error::Invalid);
        }
        let proof = providers::verify_epay(payload, signature, &self.channel, order, amount)?;
        if proof.kind != EventKind::Credit {
            return Err(Error::Denied);
        }
        let facts = serde_json::to_vec(&serde_json::json!([
            "gitstore-native-epay-v1",
            self.channel.verification.endpoint,
            self.channel.merchant,
            self.channel.environment,
            order,
            proof.transaction,
            proof.amount_minor,
            self.channel.currency
        ]))
        .map_err(|_| Error::Storage)?;
        Ok(VerifiedGoods {
            provider_endpoint: self.channel.verification.endpoint.clone(),
            merchant_id: self.channel.merchant.clone(),
            payment_id: proof.transaction,
            amount_minor: proof.amount_minor,
            facts_sha256: Sha256::digest(facts).to_vec(),
        })
    }
}
impl Drop for MerchantEpay {
    fn drop(&mut self) {
        for secret in &mut self.channel.webhook_secrets {
            secret.zeroize();
        }
    }
}
