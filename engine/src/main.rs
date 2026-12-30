//! 命令行入口。没有清理命令：清理只能在应用里预览、确认后执行。
use serde_json::json;
use tengpan::{delete, items::gb, serve, store::Ctx};

fn main() {
    delete::raise_fd_limit();
    let ctx = Ctx::from_env();
    match std::env::args().nth(1).as_deref() {
        Some("serve") => serve::serve(ctx),
        Some("mcp") => serve::mcp(ctx),
        Some("scan") => {
            let e = serve::Engine::new(ctx);
            let v = match e.handle(&json!({"cmd": "scan"}), &|_| {}) { Ok(v) => v, Err(x) => { eprintln!("{x}"); std::process::exit(1) } };
            let n = |x: &serde_json::Value| gb(x.as_u64().unwrap_or(0));
            println!("可用 {} / 共 {}，扫描 {:.1} 秒，{} 个条目", n(&v["avail"]), n(&v["total"]), v["secs"].as_f64().unwrap_or(0.0), v["entries"]);
            println!("预计可腾出：零代价 {}，可重建 {}；需确认 {}", n(&v["free"]["zero"]), n(&v["free"]["rebuild"]), n(&v["free"]["confirm"]));
            for i in v["items"].as_array().into_iter().flatten().take(40) {
                println!("{:>9} 可腾出 {:>9}  {} · {}{}", n(&i["occ"]), n(&i["free"]), i["group_name"].as_str().unwrap_or(""), i["name"].as_str().unwrap_or(""), i["block"].as_str().map(|b| format!("  ［{b}］")).unwrap_or_default());
            }
        }
        _ => println!("腾盘引擎\n  tengpan scan   只读扫描并列出可清理的内容\n  tengpan serve  供应用调用\n  tengpan mcp    MCP 服务（只读）\n环境变量 TENGPAN_ROOT 可以让引擎只处理指定的目录"),
    }
}
