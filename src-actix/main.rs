#[actix_web::main]
async fn main() -> color_eyre::Result<()> {
    trixtr_lib::run().await
}
