// `cargo run --example prepare -- <model.onnx> <directory> <provider> <half>`: prepares one graph the
// way imora-ml does and prints the path to open.

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let [_, source, directory, provider, half] = &args[..] else {
        anyhow::bail!("usage: prepare <model.onnx> <directory> <provider> <half>");
    };
    let plan = imora_onnx::plan(provider);
    let start = std::time::Instant::now();
    let graph = imora_onnx::prepare(source.as_ref(), directory.as_ref(), half == "1" || half == "true", &plan)?;
    eprintln!("{:?} in {:.2?}", plan.rewrites, start.elapsed());
    println!("{}", graph.display());
    Ok(())
}
