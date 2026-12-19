use ms_rust_cli::corpus::corpus;

fn main() {
    let parsed = corpus();
    let sections = parsed.sections().len();
    let guidelines = parsed.guidelines().count();
    println!("{sections} sections, {guidelines} guidelines");
}
