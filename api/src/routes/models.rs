use axum::extract::State;
use protocol::Model;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::Shared;

pub(super) fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new().routes(routes!(list))
}

/// List the models that colleagues can rely on
///
/// Those of the providers whose API key is set on the server.
#[utoipa::path(
    get,
    path = "/",
    tag = "administration",
    operation_id = "list_models",
    responses((status = OK, body = Vec<Model>))
)]
async fn list(State(supervisor): State<Shared>) -> axum::Json<Vec<Model>> {
    axum::Json(supervisor.models())
}
