use super::*;

/// One manifest record, in the shape `probe/PathDump.cs` writes.
const RECORD: &str = "{\n  \"kind\": \"Road\",\n  \"name\": \"Road 0\",\n  \"width\": 12.0,\n  \
     \"innerPadding\": 0.4,\n  \"outerPadding\": 1.0,\n  \"terrainOffset\": -0.125,\n  \
     \"meshOffset\": -0.5,\n  \"spline\": true,\n  \"circular\": false,\n  \"topology\": 2048\n";

#[test]
fn text_and_number_read_their_own_shapes() {
    assert_eq!(text(RECORD, "kind").as_deref(), Some("Road"));
    assert_eq!(text(RECORD, "name").as_deref(), Some("Road 0"));
    assert_eq!(number(RECORD, "topology"), Some(2048));
    assert_eq!(text(RECORD, "absent"), None);
    assert_eq!(number(RECORD, "absent"), None);
}

/// The reason `float` exists rather than reusing `number`: the two offsets that push carved terrain
/// downwards are negative, and `number` stops at the minus sign and yields nothing. Read as zero,
/// a road would be carved flat at ground level and look very nearly right.
#[test]
fn float_reads_the_negative_offsets_that_number_cannot() {
    assert_eq!(float(RECORD, "terrainOffset"), Some(-0.125));
    assert_eq!(float(RECORD, "meshOffset"), Some(-0.5));
    assert_eq!(number(RECORD, "terrainOffset"), None);

    assert_eq!(float(RECORD, "width"), Some(12.0));
    assert_eq!(float(RECORD, "innerPadding"), Some(0.4));
    assert_eq!(float(RECORD, "absent"), None);
}

#[test]
fn flag_distinguishes_true_from_false_and_absent() {
    assert!(flag(RECORD, "spline"));
    assert!(!flag(RECORD, "circular"));
    assert!(!flag(RECORD, "absent"));
}
