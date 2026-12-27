use std::path::PathBuf;

use review_server::{build_router, detect_stockfish_binary, AppState};

#[tokio::main]
async fn main() {
    let project_root = std::env::var("CHESS_PROJECT_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));

    let data_dir = project_root.join("data");
    let ui_dist = project_root.join("web").join("dist");
    let sf_path = detect_stockfish_binary(&project_root);

    println!("Project root: {}", project_root.display());
    println!("Storage data dir: {}", data_dir.display());
    println!(
        "Stockfish UCI binary: {}",
        sf_path.as_deref().unwrap_or("not detected (using Custom Rust Engine)")
    );

    let state = AppState::new(sf_path, data_dir, Some(ui_dist));
    let app = build_router(state);

    let addr = std::env::var("CHESS_BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".to_string());
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .expect("bind server address");
    println!("Chess Review Server listening on http://{addr}");
    axum::serve(listener, app).await.expect("serve axum app");
}
