use super::hub::InvalidationHub;
use super::scopes::scopes_for_mutation;
use axum::response::Response;

pub(crate) trait PublishWrites {
    fn publish_writes(self, hub: InvalidationHub) -> Self;
}

impl<S> PublishWrites for axum::Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    fn publish_writes(self, hub: InvalidationHub) -> Self {
        self.layer(axum::middleware::from_fn_with_state(hub, publish_mutations))
    }
}

pub(crate) async fn publish_mutations(
    axum::extract::State(hub): axum::extract::State<InvalidationHub>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let response = next.run(request).await;
    let status = response.status();
    if (status.is_success() || status.is_redirection())
        && let Some(scopes) = scopes_for_mutation(&method, &path)
    {
        hub.publish(&scopes);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::publish_mutations;
    use crate::sync::hub::InvalidationHub;
    use axum::{
        Router,
        body::Body,
        http::{Request, StatusCode},
        routing::post,
    };
    use futures::StreamExt;
    use std::time::Duration;
    use tower::ServiceExt;

    #[tokio::test]
    async fn a_rejected_post_does_not_publish() {
        let hub = InvalidationHub::new();
        let app = Router::new()
            .route("/watchlists", post(|| async { StatusCode::BAD_REQUEST }))
            .layer(axum::middleware::from_fn_with_state(
                hub.clone(),
                publish_mutations,
            ));
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/watchlists")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        let pending = tokio::time::timeout(
            Duration::from_millis(50),
            std::pin::pin!(hub.subscribe(Some(0))).next(),
        )
        .await;
        assert!(pending.is_err());
    }
}
