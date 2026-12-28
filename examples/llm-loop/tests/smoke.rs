use llm_loop_demo::run_pipeline;

#[test]
fn pipeline_formats_rows() {
    let out = run_pipeline(&[1, 2]);
    assert!(out.len() > 2);
}
