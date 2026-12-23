use axum::extract::State;
use axum::http::StatusCode;
use protocol::ErrorBody;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::error::ApiError;
use super::extract::Path;
use super::{Shared, blocking};

pub(super) fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new().routes(routes!(trust, distrust))
}

/// Let agents read a site without asking
///
/// This includes its subdomains. Agents already waiting for an approval still do.
#[utoipa::path(
    put,
    path = "/{domain}",
    tag = "administration",
    operation_id = "trust_site",
    params(("domain" = String, Path, example = "example.com")),
    responses(
        (status = NO_CONTENT),
        (status = UNPROCESSABLE_ENTITY, body = ErrorBody, description = "Not a domain")
    )
)]
async fn trust(
    State(supervisor): State<Shared>,
    Path(domain): Path<String>,
) -> Result<StatusCode, ApiError> {
    blocking(supervisor, move |supervisor| supervisor.trust_site(&domain)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Make agents ask again before reading a site
///
/// Those of the server's settings can't be changed.
#[utoipa::path(
    delete,
    path = "/{domain}",
    tag = "administration",
    operation_id = "distrust_site",
    params(("domain" = String, Path, example = "example.com")),
    responses(
        (status = NO_CONTENT),
        (status = UNPROCESSABLE_ENTITY, body = ErrorBody, description = "Not a domain")
    )
)]
async fn distrust(
    State(supervisor): State<Shared>,
    Path(domain): Path<String>,
) -> Result<StatusCode, ApiError> {
    blocking(supervisor, move |supervisor| {
        supervisor.distrust_site(&domain)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
