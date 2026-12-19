use super::*;

#[derive(Default)]
struct FakeCdp(Vec<String>);

impl CdpDiscard for FakeCdp {
    type Error = ();

    async fn freeze(&mut self, target_id: &str) -> Result<(), Self::Error> {
        self.0.push(format!("freeze:{target_id}"));
        Ok(())
    }

    async fn discard(&mut self, target_id: &str) -> Result<(), Self::Error> {
        self.0.push(format!("discard:{target_id}"));
        Ok(())
    }

    async fn proposal(&mut self, proposal: doghot_rest::Proposal) -> Result<(), Self::Error> {
        self.0.push(format!("proposal:{}", proposal.target_id));
        Ok(())
    }
}

#[tokio::test]
async fn rest_effects_call_the_cdp_adapter_with_target_ids() {
    let mut fake = FakeCdp::default();
    let mut ctrl = RestController::new(
        RestMachine::new(doghot_rest::RestConfig {
            light_after_ms: 1,
            deep_after_ms: 100,
            ..Default::default()
        }),
        -1,
    );
    let input = RestInput {
        last_agent_ms: 0,
        last_human_ms: 0,
        tabs: vec![doghot_rest::TabInfo {
            id: 2,
            target_id: "target-b".into(),
            ..Default::default()
        }],
    };
    ctrl.tick(2, &input, &mut fake).await.unwrap();
    assert_eq!(fake.0, ["freeze:target-b"]);
}

#[test]
fn activity_recorders_update_independent_timestamps() {
    let before = activity();
    record_agent_activity();
    let agent = activity();
    record_human_activity();
    let both = activity();
    assert!(agent.0 >= before.0);
    assert_eq!(agent.1, before.1);
    assert!(both.1 >= agent.1);
    assert!(both.0 >= agent.0);
}
