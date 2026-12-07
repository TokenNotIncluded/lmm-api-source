//! Independent service credential and bounded typed Git store operations.
use super::{Error, GitStore};
use crate::internal_rpc::pb;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{sync::Arc, time::Duration};
use subtle::ConstantTimeEq;
use tokio::sync::Semaphore;
use tonic::{Request, Response, Status, metadata::MetadataMap};
use zeroize::Zeroizing;

#[derive(Clone)]
pub struct GitStoreRpc {
    store: GitStore,
    token_digest: [u8; 32],
    slots: Arc<Semaphore>,
}
fn single<'a>(metadata: &'a MetadataMap, key: &'static str) -> Result<&'a str, Status> {
    let mut values = metadata.get_all(key).iter();
    let value = values
        .next()
        .ok_or_else(|| Status::unauthenticated("missing Git store authority"))?;
    if values.next().is_some() {
        return Err(Status::unauthenticated("duplicate Git store authority"));
    }
    value
        .to_str()
        .map_err(|_| Status::unauthenticated("invalid Git store authority"))
}
fn status(error: Error) -> Status {
    match error {
        Error::Invalid => Status::invalid_argument("invalid Git store request"),
        Error::Unauthorized => Status::unauthenticated("invalid current user credential"),
        Error::Forbidden => Status::permission_denied("Git store authority denied"),
        Error::Conflict => Status::already_exists("frozen Git store command or revision changed"),
        Error::Missing => {
            Status::not_found("Git store fact not found; payment outcome remains unknown")
        }
        Error::Pending => Status::failed_precondition("Git store operation remains pending"),
        Error::Retry | Error::Storage => {
            Status::unavailable("Git store outcome may be unknown; reconcile original command")
        }
    }
}
fn json<T: Serialize>(
    result: super::Result<T>,
) -> Result<Response<pb::GitStoreJsonResponse>, Status> {
    let result_json = serde_json::to_vec(&result.map_err(status)?)
        .map_err(|_| Status::internal("Git store response unavailable"))?;
    Ok(Response::new(pb::GitStoreJsonResponse { result_json }))
}
impl GitStoreRpc {
    pub fn new(store: GitStore, token: &[u8]) -> super::Result<Self> {
        if !(32..=256).contains(&token.len()) || !token.iter().all(u8::is_ascii_graphic) {
            return Err(Error::Invalid);
        }
        Ok(Self {
            store,
            token_digest: Sha256::digest(token).into(),
            slots: Arc::new(Semaphore::new(4)),
        })
    }
    pub fn features(&self) -> Vec<String> {
        [
            "gitstore.balance.v1",
            "gitstore.seller-epay.v1",
            "gitstore.fee.v1",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect()
    }
    fn check(&self, metadata: &MetadataMap, major: u32) -> Result<(), Status> {
        let bearer = single(metadata, "authorization")?
            .strip_prefix("Bearer ")
            .ok_or_else(|| Status::unauthenticated("invalid Git store service credential"))?;
        let digest: [u8; 32] = Sha256::digest(bearer.as_bytes()).into();
        if !(32..=256).contains(&bearer.len()) || !bool::from(digest.ct_eq(&self.token_digest)) {
            return Err(Status::unauthenticated(
                "invalid Git store service credential",
            ));
        }
        if major != 1 || single(metadata, "x-lmm-protocol")? != "1" {
            return Err(Status::failed_precondition(
                "unsupported Git store protocol",
            ));
        }
        Ok(())
    }
    fn user(&self, metadata: &MetadataMap) -> Result<Zeroizing<String>, Status> {
        let user = single(metadata, "x-lmm-user-credential")?;
        if !(32..=256).contains(&user.len()) {
            return Err(Status::unauthenticated("invalid current user credential"));
        }
        Ok(Zeroizing::new(user.to_owned()))
    }
    fn slot(&self) -> Result<tokio::sync::SemaphorePermit<'_>, Status> {
        self.slots
            .try_acquire()
            .map_err(|_| Status::resource_exhausted("Git store busy"))
    }
}
const DEADLINE: Duration = Duration::from_secs(10);
fn deadline() -> Status {
    Status::deadline_exceeded("Git store outcome may be unknown; reconcile original command")
}

#[tonic::async_trait]
impl pb::core_git_store_server::CoreGitStore for GitStoreRpc {
    async fn quote_git_store(
        &self,
        request: Request<pb::GitStoreCommandRequest>,
    ) -> Result<Response<pb::GitStoreJsonResponse>, Status> {
        self.check(request.metadata(), request.get_ref().protocol_major)?;
        let user = self.user(request.metadata())?;
        let _slot = self.slot()?;
        let value = request.into_inner();
        json(
            tokio::time::timeout(DEADLINE, self.store.quote(&user, &value.command_json))
                .await
                .map_err(|_| deadline())?,
        )
    }
    async fn authorize_git_store(
        &self,
        request: Request<pb::GitStoreCommandRequest>,
    ) -> Result<Response<pb::GitStoreJsonResponse>, Status> {
        self.check(request.metadata(), request.get_ref().protocol_major)?;
        let user = self.user(request.metadata())?;
        let _slot = self.slot()?;
        let value = request.into_inner();
        json(
            tokio::time::timeout(DEADLINE, self.store.authorize(&user, &value.command_json))
                .await
                .map_err(|_| deadline())?,
        )
    }
    async fn complete_git_store(
        &self,
        request: Request<pb::GitStoreCompleteRequest>,
    ) -> Result<Response<pb::GitStoreJsonResponse>, Status> {
        self.check(request.metadata(), request.get_ref().protocol_major)?;
        let _slot = self.slot()?;
        let value = request.into_inner();
        json(
            tokio::time::timeout(
                DEADLINE,
                self.store.complete(
                    &value.command_json,
                    &value.payment_reference,
                    &value.payment_command_hash,
                    &value.delivery_reference,
                ),
            )
            .await
            .map_err(|_| deadline())?,
        )
    }
    async fn query_git_store(
        &self,
        request: Request<pb::GitStoreCommandRequest>,
    ) -> Result<Response<pb::GitStoreJsonResponse>, Status> {
        self.check(request.metadata(), request.get_ref().protocol_major)?;
        let _slot = self.slot()?;
        let value = request.into_inner();
        json(
            tokio::time::timeout(DEADLINE, self.store.query(&value.command_json))
                .await
                .map_err(|_| deadline())?,
        )
    }
    async fn get_git_store_merchant(
        &self,
        request: Request<pb::GitStoreMerchantReadRequest>,
    ) -> Result<Response<pb::GitStoreJsonResponse>, Status> {
        self.check(request.metadata(), request.get_ref().protocol_major)?;
        let user = self.user(request.metadata())?;
        let _slot = self.slot()?;
        json(
            tokio::time::timeout(DEADLINE, self.store.merchant(&user))
                .await
                .map_err(|_| deadline())?,
        )
    }
    async fn get_git_store_payment_methods(
        &self,
        request: Request<pb::GitStorePaymentMethodsRequest>,
    ) -> Result<Response<pb::GitStoreJsonResponse>, Status> {
        self.check(request.metadata(), request.get_ref().protocol_major)?;
        let user = self.user(request.metadata())?;
        let _slot = self.slot()?;
        let value = request.into_inner();
        json(
            tokio::time::timeout(DEADLINE, self.store.payment_methods(&user, value.seller_id))
                .await
                .map_err(|_| deadline())?,
        )
    }
    async fn configure_git_store_merchant(
        &self,
        request: Request<pb::GitStoreMerchantRequest>,
    ) -> Result<Response<pb::GitStoreJsonResponse>, Status> {
        self.check(request.metadata(), request.get_ref().protocol_major)?;
        let user = self.user(request.metadata())?;
        let _slot = self.slot()?;
        let bytes = Zeroizing::new(request.into_inner().configuration_json);
        json(
            tokio::time::timeout(DEADLINE, self.store.configure_merchant(&user, &bytes))
                .await
                .map_err(|_| deadline())?,
        )
    }
    async fn admit_git_store_epay(
        &self,
        request: Request<pb::GitStoreEpayRequest>,
    ) -> Result<Response<pb::GitStoreJsonResponse>, Status> {
        self.check(request.metadata(), request.get_ref().protocol_major)?;
        let _slot = self.slot()?;
        let value = request.into_inner();
        json(
            tokio::time::timeout(
                DEADLINE,
                self.store
                    .admit_epay(&value.order_id, &value.signed_payload, &value.signature),
            )
            .await
            .map_err(|_| deadline())?,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{Account, AccountKind};
    use crate::commerce::git_store::Policy;
    use pb::core_git_store_server::CoreGitStore;
    const SERVICE: &str = "gitstore-service-only-synthetic-token-0001";
    fn rpc() -> GitStoreRpc {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://unused:unused@127.0.0.1:1/unused")
            .unwrap();
        let store = GitStore::new(
            pool,
            Policy {
                platform_account: Account {
                    kind: AccountKind::Personal,
                    id: 9,
                },
                fee_basis_points: 500,
                epay_notify_url: "https://shop.example.test/notify".into(),
                epay_return_url: "https://shop.example.test/return".into(),
            },
            vec![61; 32],
        )
        .unwrap();
        GitStoreRpc::new(store, SERVICE.as_bytes()).unwrap()
    }
    fn request() -> Request<pb::GitStoreCommandRequest> {
        let mut request = Request::new(pb::GitStoreCommandRequest {
            protocol_major: 1,
            command_json: vec![],
        });
        request.metadata_mut().insert(
            "authorization",
            format!("Bearer {SERVICE}").parse().unwrap(),
        );
        request
            .metadata_mut()
            .insert("x-lmm-protocol", "1".parse().unwrap());
        request
    }
    #[tokio::test]
    async fn independent_authority_protocol_and_current_user_are_required_before_database_access() {
        let rpc = rpc();
        let mut bad = request();
        bad.metadata_mut().remove("authorization");
        assert_eq!(
            rpc.authorize_git_store(bad).await.unwrap_err().code(),
            tonic::Code::Unauthenticated
        );
        let mut bad = request();
        bad.metadata_mut().insert(
            "authorization",
            "Bearer wrong-control-service-credential-0000"
                .parse()
                .unwrap(),
        );
        assert_eq!(
            rpc.query_git_store(bad).await.unwrap_err().code(),
            tonic::Code::Unauthenticated
        );
        let mut bad = request();
        bad.metadata_mut().append(
            "authorization",
            format!("Bearer {SERVICE}").parse().unwrap(),
        );
        assert_eq!(
            rpc.query_git_store(bad).await.unwrap_err().code(),
            tonic::Code::Unauthenticated
        );
        let mut bad = request();
        bad.get_mut().protocol_major = 2;
        assert_eq!(
            rpc.query_git_store(bad).await.unwrap_err().code(),
            tonic::Code::FailedPrecondition
        );
        assert_eq!(
            rpc.authorize_git_store(request()).await.unwrap_err().code(),
            tonic::Code::Unauthenticated
        );
        // Service-only recovery still validates the complete frozen command;
        // no current-user credential is fabricated by a background worker.
        assert_eq!(
            rpc.query_git_store(request()).await.unwrap_err().code(),
            tonic::Code::InvalidArgument
        );
        let mut bad = request();
        bad.metadata_mut()
            .insert("x-lmm-user-credential", "x".repeat(32).parse().unwrap());
        bad.metadata_mut()
            .append("x-lmm-user-credential", "y".repeat(32).parse().unwrap());
        assert_eq!(
            rpc.authorize_git_store(bad).await.unwrap_err().code(),
            tonic::Code::Unauthenticated
        );
    }
    #[tokio::test]
    async fn bounded_slots_do_not_wait_and_all_financial_features_are_explicit() {
        let rpc = rpc();
        let slots = (0..4).map(|_| rpc.slot().unwrap()).collect::<Vec<_>>();
        assert_eq!(
            rpc.slot().unwrap_err().code(),
            tonic::Code::ResourceExhausted
        );
        assert_eq!(
            rpc.features(),
            vec![
                "gitstore.balance.v1",
                "gitstore.seller-epay.v1",
                "gitstore.fee.v1"
            ]
        );
        drop(slots);
        assert!(rpc.slot().is_ok());
    }
}
