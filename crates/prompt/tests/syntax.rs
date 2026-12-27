use piron_prompt::{completion, file_reference};

#[test]
fn references_and_completion_boundaries_match_phone() {
    let cases: serde_json::Value = serde_json::from_str(include_str!("syntax.json")).unwrap();
    assert_eq!(
        cases["images"],
        serde_json::json!({
            "maxImages": piron_prompt::MAX_IMAGES, "maxEdge": piron_prompt::MAX_EDGE,
            "keepBytes": piron_prompt::KEEP_BYTES, "jpegQuality": piron_prompt::JPEG_QUALITY,
            "types": piron_prompt::IMAGE_TYPES,
        })
    );
    for pair in cases["files"].as_array().unwrap() {
        assert_eq!(file_reference(pair[0].as_str().unwrap()), pair[1]);
    }
    for pair in cases["words"].as_array().unwrap() {
        let text = pair[0].as_str().unwrap();
        assert_eq!(
            completion(text, text.len()).map(|(start, _)| &text[start..]),
            pair[1].as_str()
        );
    }
}
