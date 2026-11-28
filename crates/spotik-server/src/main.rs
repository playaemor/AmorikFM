use spotik_core::config::AppPaths;
use spotik_core::start_server;

#[tokio::main]
async fn main() {
    let paths = AppPaths::discover();
    let bind_host = std::env::var("AMORIK_HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
    let port_override = std::env::var("AMORIK_PORT")
        .ok()
        .and_then(|v| v.parse::<u16>().ok());

    match start_server(paths, Some(bind_host), port_override).await {
        Ok((addr, _state, handle)) => {
            let port = addr.port();
            println!("AmorikFM Web Server: http://127.0.0.1:{port}");
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = handle => {}
            }
        }
        Err(err) => {
            eprintln!("AmorikFM Server error: {:?}", err);
            std::process::exit(1);
        }
    }
}
