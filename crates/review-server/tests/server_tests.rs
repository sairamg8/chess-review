use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use review_server::{build_router, AppState};
use tower::util::ServiceExt;

#[tokio::test]
async fn sse_disconnect_cancels_background_review_job() {
    let tmp = std::env::temp_dir().join(format!("chess-review-test-{}", uuid::Uuid::new_v4()));
    let state = AppState::new(None, tmp.clone(), None);
    let app = build_router(state.clone());

    let pgn = "1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 4. Ba4 Nf6 5. O-O Be7 6. Re1 b5 7. Bb3 d6";
    let body = serde_json::json!({
        "pgn": pgn,
        "engine": "custom_rust",
        "nodes_per_ply": 50000,
        "two_pass": true
    })
    .to_string();

    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/reviews")
                .header("content-type", "application/json")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), 4096).await.unwrap();
    let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let job_id = v["job_id"].as_str().unwrap().to_string();

    // Open SSE stream then immediately drop it (simulates user closing tab / cancelling)
    let sse_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/api/reviews/{job_id}/events"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sse_resp.status(), StatusCode::OK);
    drop(sse_resp);

    tokio::time::sleep(Duration::from_millis(50)).await;
    let jobs = state.jobs.read().await;
    let job = jobs.get(&job_id).unwrap();
    assert!(
        job.cancel.is_cancelled(),
        "SSE drop must trigger CancellationToken"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}
