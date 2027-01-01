use shoebox_testkit::{wait_until, Cluster};
use std::time::Duration;

#[tokio::test]
async fn random_partitions_heal_to_convergence() {
    let c = Cluster::new(4).await.unwrap();
    // Deterministic LCG schedule: partition random pairs, heal, repeat.
    let mut state: u64 = 0x9E3779B97F4A7C15;
    let mut next = || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        (state >> 33) as usize
    };
    for _ in 0..20 {
        let a = next() % 4;
        let b = next() % 4;
        if a != b {
            c.partition(a, b);
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
        c.heal();
    }
    for from in 0..4 {
        for to in 0..4 {
            if from != to {
                let ok = tokio::time::timeout(
                    Duration::from_secs(10),
                    c.node(from).ping(c.node(to).id()),
                )
                .await;
                assert!(ok.is_ok_and(|r| r.is_ok()), "{from} -> {to} after chaos");
            }
        }
    }
    c.shutdown().await;
}
