use super::*;

fn alloc(name: &'static str, bytes: usize) -> Alloc {
    Alloc { name, bytes, note: "" }
}

#[test]
fn the_total_sums_every_group() {
    let footprint = Footprint::default()
        .group("a", vec![alloc("one", 100), alloc("two", 200)])
        .group("b", vec![alloc("three", 700)]);
    assert_eq!(footprint.total(), 1000);
}

#[test]
fn the_table_lists_allocations_largest_first() {
    let footprint = Footprint::default()
        .group("a", vec![alloc("small", 1 << 20), alloc("huge", 9 << 20)])
        .group("b", vec![alloc("middle", 5 << 20)]);
    let table = footprint.table();
    let position = |needle: &str| table.find(needle).expect("row present");
    assert!(position("huge") < position("middle"));
    assert!(position("middle") < position("small"));
}

/// The unit boundaries are where a formatter is usually wrong, and this table is read as evidence.
#[test]
fn bytes_format_at_the_unit_boundaries() {
    assert_eq!(format_bytes(1023), "1.0 KB");
    assert_eq!(format_bytes(1 << 20), "1.0 MB");
    assert_eq!(format_bytes(1 << 30), "1.00 GB");
}

/// Without the feature there is nothing to reconcile against, and saying so beats printing a zero
/// that reads as "nothing was allocated".
#[test]
fn reconcile_says_so_when_the_allocator_is_not_installed() {
    if !tracking() {
        assert!(reconcile(1000).contains("memprofile"));
    }
}
