//! Platform-custodied native age X25519 identities; only recipients leave Core.
//!
//! The installation master key and derivation domain are permanent identity
//! material. Changing either changes every user's key; there is no DB backfill.
use super::{IdentityError, IdentityStore};
use bech32::{Bech32, Hrp};
use hkdf::Hkdf;
use serde::Serialize;
use sha2::Sha256;
use std::sync::Arc;
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

const KEY_BYTES: usize = 32;
const DERIVATION_DOMAIN: &[u8] = b"lmm-core-user-age-x25519-v1";

/// Public directory projection. It deliberately cannot carry secret material
/// or other profile fields, and it is not an authority or decryption token.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AgePublicKey {
    pub user_id: i64,
    pub age_public_key: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AgePublicKeyError {
    Unavailable,
    NotFound,
    Storage,
}

/// No Debug or Serialize implementation. Cloned stores share this allocation.
pub(super) struct AgeMasterKey {
    material: Zeroizing<Vec<u8>>,
}

impl AgeMasterKey {
    fn new(material: Vec<u8>) -> Result<Self, IdentityError> {
        // Own and wipe the caller's allocation, including validation failures.
        let material = Zeroizing::new(material);
        if material.len() != KEY_BYTES || material.iter().all(|byte| *byte == 0) {
            return Err(IdentityError::Invalid);
        }
        Ok(Self { material })
    }

    fn public_key(&self, user_id: i64) -> Result<String, IdentityError> {
        if user_id <= 0 {
            return Err(IdentityError::Invalid);
        }
        // Fixed domain + fixed-width immutable ID: names, passwords, session
        // generations, roles and email changes never change the identity.
        let mut material = Zeroizing::new([0_u8; KEY_BYTES]);
        Hkdf::<Sha256>::new(Some(DERIVATION_DOMAIN), &self.material)
            .expand(&user_id.to_be_bytes(), &mut *material)
            .map_err(|_| IdentityError::Storage)?;
        let secret = StaticSecret::from(*material);
        recipient(&PublicKey::from(&secret))
    }
}

fn recipient(public_key: &PublicKey) -> Result<String, IdentityError> {
    // Native age uses the original Bech32 checksum, not Bech32m.
    // https://c2sp.org/age@v1.1.0#the-x25519-recipient-type
    let hrp = Hrp::parse("age").map_err(|_| IdentityError::Storage)?;
    bech32::encode::<Bech32>(hrp, public_key.as_bytes()).map_err(|_| IdentityError::Storage)
}

impl IdentityStore {
    /// Load an independently generated, stable raw 32-byte master key. Core
    /// neither generates it on startup nor exports derived private identities.
    pub fn with_age_master_key(mut self, material: Vec<u8>) -> Result<Self, IdentityError> {
        self.age_master_key = Some(Arc::new(AgeMasterKey::new(material)?));
        Ok(self)
    }

    /// Called only after the browser session has authorized this user. Missing
    /// optional configuration must not break the existing self-profile response.
    pub(super) fn configured_age_public_key(
        &self,
        user_id: i64,
    ) -> Result<Option<String>, IdentityError> {
        self.age_master_key
            .as_ref()
            .map(|key| key.public_key(user_id))
            .transpose()
    }

    /// Public, read-only lookup. Existence and both active flags are checked
    /// before returning a recipient; no profile or account data is projected.
    pub async fn age_public_key(&self, user_id: i64) -> Result<AgePublicKey, AgePublicKeyError> {
        if user_id <= 0 {
            return Err(AgePublicKeyError::NotFound);
        }
        let master = self
            .age_master_key
            .as_ref()
            .ok_or(AgePublicKeyError::Unavailable)?;
        let active: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM core_identity.users u JOIN core_identity.accounts a ON a.id=u.personal_account_id WHERE u.id=$1 AND u.active AND a.active)",
        )
        .bind(user_id)
        .fetch_one(&self.pool)
        .await
        .map_err(|_| AgePublicKeyError::Storage)?;
        if !active {
            return Err(AgePublicKeyError::NotFound);
        }
        Ok(AgePublicKey {
            user_id,
            age_public_key: master
                .public_key(user_id)
                .map_err(|_| AgePublicKeyError::Storage)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_age_recipient_matches_the_published_specification_vector() {
        // C2SP age v1.1.0's X25519 example is the public test identity 0x42 * 32.
        let secret = StaticSecret::from([0x42; KEY_BYTES]);
        assert_eq!(
            recipient(&PublicKey::from(&secret)).unwrap(),
            "age1zvkyg2lqzraa2lnjvqej32nkuu0ues2s82hzrye869xeexvn73equnujwj"
        );
    }

    #[test]
    fn stable_master_and_user_are_the_only_key_inputs() {
        let master = AgeMasterKey::new(vec![7; KEY_BYTES]).unwrap();
        let reopened = AgeMasterKey::new(vec![7; KEY_BYTES]).unwrap();
        let other_master = AgeMasterKey::new(vec![8; KEY_BYTES]).unwrap();
        let first = master.public_key(1).unwrap();
        assert_eq!(first, reopened.public_key(1).unwrap());
        assert_ne!(first, master.public_key(2).unwrap());
        // There is deliberately no persisted fingerprint to detect a wrong
        // root. It yields another valid identity, so operators must preserve it.
        assert_ne!(first, other_master.public_key(1).unwrap());
        let (hrp, public) = bech32::decode(&first).unwrap();
        assert_eq!(hrp, Hrp::parse("age").unwrap());
        assert_eq!(public.len(), KEY_BYTES);
        assert_eq!(first.len(), 62);
        for invalid in [i64::MIN, -1, 0] {
            assert_eq!(master.public_key(invalid), Err(IdentityError::Invalid));
        }
        assert!(master.public_key(i64::MAX).is_ok());
    }

    #[test]
    fn master_requires_exact_nonzero_raw_material_and_dto_has_only_public_fields() {
        for material in [vec![], vec![1; 31], vec![1; 33], vec![0; KEY_BYTES]] {
            assert!(matches!(
                AgeMasterKey::new(material),
                Err(IdentityError::Invalid)
            ));
        }
        let master = AgeMasterKey::new(vec![9; KEY_BYTES]).unwrap();
        let public = master.public_key(42).unwrap();
        let dto = AgePublicKey {
            user_id: 42,
            age_public_key: public.clone(),
        };
        assert_eq!(
            serde_json::to_value(dto).unwrap(),
            serde_json::json!({"user_id": 42, "age_public_key": public})
        );
        fn secret_is_zeroized_on_drop<T: zeroize::ZeroizeOnDrop>() {}
        secret_is_zeroized_on_drop::<StaticSecret>();
    }
}
