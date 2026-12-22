//! `rdil-dap [--lldb-dap <path>] [--trace <file>]`: a DAP adapter on stdin/stdout that runs
//! lldb-dap and shows .dil lines (see the crate's docs). Point a client's debug adapter at
//! it as it would be at lldb-dap; a `launch`/`attach` may name `dilmaps` (folders), else the
//! maps beside the program's build are read.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut lldb = None;
    let mut trace = std::env::var_os("RDIL_DAP_TRACE").map(std::path::PathBuf::from);
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--lldb-dap" if i + 1 < args.len() => {
                i += 1;
                lldb = Some(std::path::PathBuf::from(&args[i]));
            }
            "--trace" if i + 1 < args.len() => {
                i += 1;
                trace = Some(std::path::PathBuf::from(&args[i]));
            }
            "--version" => {
                println!("rdil-dap {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            other => {
                eprintln!("rdil-dap: unknown argument {other} (it takes --lldb-dap <path>, --trace <file>)");
                std::process::exit(2);
            }
        }
        i += 1;
    }
    let Some(lldb_dap) = lldb.or_else(rdil_dap::find_lldb_dap) else {
        eprintln!("rdil-dap: no lldb-dap: run tools/dil-debugger/fetch_llvm.sh in the repository, or set RDIL_LLDB_DAP");
        std::process::exit(2);
    };
    let opt = rdil_dap::proxy::Options { lldb_dap, init_commands: rdil_dap::init_commands(), trace };
    std::process::exit(rdil_dap::proxy::run(opt));
}
