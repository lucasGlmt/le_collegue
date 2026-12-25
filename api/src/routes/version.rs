use axum::Json;
use protocol::Version;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::Shared;

pub(super) fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new().routes(routes!(read))
}

/// Read the version of the server
///
/// Clients work with all servers whose version starts with the same number, unless they
/// are older. This route never changes, so that any client can tell.
#[utoipa::path(
    get,
    path = "/",
    tag = "health",
    operation_id = "read_version",
    responses((status = OK, body = Version))
)]
async fn read() -> Json<Version> {
    Json(Version {
        version: env!("CARGO_PKG_VERSION").into(),
    })
}
