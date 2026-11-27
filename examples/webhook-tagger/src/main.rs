//! Runs the example tagger (see the library's description).
//!
//! ```sh
//! ICV_URL=http://nas.local:8484 \
//! ICV_TOKEN=icv_... \
//! ICV_WEBHOOK_SECRET=whsec_... \
//! ICV_NAMESPACE=example-tagger \
//! LISTEN=0.0.0.0:8600 \
//! cargo run -p icv-example-tagger
//! ```
//!
//! The webhook then goes to `http://<this machine>:8600/webhook`.

use icv_example_tagger::{Config, Tagger, router};

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| {
        eprintln!("set {name} (see the description at the top of main.rs)");
        std::process::exit(2);
    })
}

#[tokio::main]
async fn main() {
    let config = Config {
        vault_url: var("ICV_URL"),
        token: var("ICV_TOKEN"),
        secret: var("ICV_WEBHOOK_SECRET"),
        namespace: std::env::var("ICV_NAMESPACE").unwrap_or_else(|_| "example-tagger".into()),
    };
    let listen = std::env::var("LISTEN").unwrap_or_else(|_| "0.0.0.0:8600".into());
    let listener = match tokio::net::TcpListener::bind(&listen).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("cannot listen on {listen}: {e}");
            std::process::exit(1);
        }
    };
    eprintln!("listening on {listen}; webhooks go to /webhook");
    let app = router(Tagger::new(config));
    if let Err(e) = axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
    {
        eprintln!("the server stopped: {e}");
        std::process::exit(1);
    }
}
