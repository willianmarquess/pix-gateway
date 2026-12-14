use mongodb::{Client, bson::doc};

pub(crate) async fn connect(uri: &str) -> mongodb::error::Result<Client> {
    let client = Client::with_uri_str(uri).await?;
    client
        .database("admin")
        .run_command(doc! { "ping": 1 })
        .await?;

    Ok(client)
}
