//! Say what the entry points of a WGSL file cost to compile: `weigh_shader FILE [ENTRY]`.
use thrum_shader_check::weight::weigh;

fn main() {
    let mut arguments = std::env::args().skip(1);
    let file = arguments.next().expect("a WGSL file");
    let entry = arguments.next();
    let source = std::fs::read_to_string(&file).expect("read the file");
    let mut weights: Vec<_> = weigh(&source).into_iter().collect();
    weights.sort_by_key(|(_, weight)| std::cmp::Reverse(weight.total));
    for (name, weight) in weights {
        if entry.as_ref().is_none_or(|entry| *entry == name) {
            #[expect(clippy::print_stdout, reason = "the weight is this tool's output")]
            {
                println!("{name}: {weight}");
            }
        }
    }
}
