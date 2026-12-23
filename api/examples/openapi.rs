//! Prints the OpenAPI description of the API, from which the types of the web
//! app are generated.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("{}", api::openapi().to_pretty_json()?);
    Ok(())
}
