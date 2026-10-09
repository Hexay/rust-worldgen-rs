use super::Par;
use std::panic::{catch_unwind, AssertUnwindSafe};

#[test]
fn a_panicking_job_reaches_the_caller_and_leaves_the_pool_usable() {
    let par = Par::new(0);
    if par.threads() == 1 {
        return;
    }
    let mut cells = vec![0u32; 4096];
    let raised = catch_unwind(AssertUnwindSafe(|| {
        par.map1(&mut cells, 1, |start, _| {
            if start == 0 {
                panic!("job failed");
            }
        });
    }));
    let payload = raised.expect_err("the job's panic was swallowed");
    assert_eq!(payload.downcast_ref::<&str>(), Some(&"job failed"));

    par.map1(&mut cells, 1, |start, part| {
        for (k, cell) in part.iter_mut().enumerate() {
            *cell = (start + k) as u32;
        }
    });
    assert!(cells.iter().enumerate().all(|(i, &cell)| cell == i as u32));
}
