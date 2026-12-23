//! Upisuje ugrađene primere kao fajlove: `cargo run -p openetap-core --example export_examples -- <folder>`

fn main() -> std::io::Result<()> {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("zadaj izlazni folder"));
    std::fs::create_dir_all(&dir)?;
    for (i, example) in openetap_core::catalog::catalog().examples.iter().enumerate() {
        std::fs::write(
            dir.join(format!("primer{}.json", i + 1)),
            example.build().map_err(std::io::Error::other)?.to_json(),
        )?;
    }
    Ok(())
}
