fn main() {
    let lines = llm_loop_demo::run_pipeline(&[1, 2, 3]);
    println!("lines={}", lines.len());
}
