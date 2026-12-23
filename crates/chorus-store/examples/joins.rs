//! What the matching rules of this build would join in a library: runs them on a **copy** of its database.
//! `cargo run -p chorus-store --example joins -- copy.db`; the second pass must find nothing left to do.

use chorus_store::{Store, StoreOptions};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("give a copy of the database, never the one in use")?;
    let store = Store::open(std::path::Path::new(&path), &StoreOptions::default()).await?;
    for pass in 1..=2 {
        let t = std::time::Instant::now();
        println!("pass {pass}: {:?} in {:?}", store.identify().await?, t.elapsed());
    }
    store.close().await;
    Ok(())
}
