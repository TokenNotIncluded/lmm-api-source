//! Authenticated management of application registrations.
use super::*;
use crate::identity::oauth_client_registry::{NewClient, RegisteredClient};

pub(super) fn routes() -> Router<IdentityStore> {
    Router::new()
        .route(
            "/core/v1/oauth-clients",
            get(list_personal).post(create_personal),
        )
        .route("/core/v1/oauth-clients/{id}", delete(disable_personal))
        .route(
            "/core/v1/admin/oauth-clients",
            get(list_platform).post(create_platform),
        )
        .route(
            "/core/v1/admin/oauth-clients/{id}",
            delete(disable_platform),
        )
}

async fn list_personal(
    State(store): State<IdentityStore>,
    headers: HeaderMap,
) -> Result<Json<Vec<RegisteredClient>>> {
    Ok(Json(
        store.list_oauth_clients(bearer(&headers)?, false).await?,
    ))
}

async fn list_platform(
    State(store): State<IdentityStore>,
    headers: HeaderMap,
) -> Result<Json<Vec<RegisteredClient>>> {
    Ok(Json(
        store.list_oauth_clients(bearer(&headers)?, true).await?,
    ))
}

async fn create_personal(
    State(store): State<IdentityStore>,
    headers: HeaderMap,
    Json(input): Json<NewClient>,
) -> Result<(StatusCode, Json<RegisteredClient>)> {
    let client = store
        .register_oauth_client(bearer(&headers)?, input, false)
        .await?;
    Ok((StatusCode::CREATED, Json(client)))
}

async fn create_platform(
    State(store): State<IdentityStore>,
    headers: HeaderMap,
    Json(input): Json<NewClient>,
) -> Result<(StatusCode, Json<RegisteredClient>)> {
    let client = store
        .register_oauth_client(bearer(&headers)?, input, true)
        .await?;
    Ok((StatusCode::CREATED, Json(client)))
}

async fn disable_personal(
    State(store): State<IdentityStore>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    store
        .disable_oauth_client(bearer(&headers)?, &id, false)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn disable_platform(
    State(store): State<IdentityStore>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    store
        .disable_oauth_client(bearer(&headers)?, &id, true)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
