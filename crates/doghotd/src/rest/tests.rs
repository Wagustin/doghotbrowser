use super::*;

#[derive(Default)]
struct FakeCdp(Vec<String>);

impl CdpDiscard for FakeCdp {
    type Error = ();

    async fn freeze(&mut self, tab: u32) -> Result<(), Self::Error> {
        self.0.push(format!("freeze:{tab}"));
        Ok(())
    }

    async fn discard(&mut self, tab: u32) -> Result<(), Self::Error> {
        self.0.push(format!("discard:{tab}"));
        Ok(())
    }

    async fn proposal(&mut self, proposal: doghot_rest::Proposal) -> Result<(), Self::Error> {
        self.0.push(format!("proposal:{}", proposal.tab));
        Ok(())
    }
}

#[tokio::test]
async fn rest_effects_call_the_cdp_adapter() {
    let mut fake = FakeCdp::default();
    apply_effects(
        vec![
            RestEffect::Freeze(2),
            RestEffect::Discard(3),
            RestEffect::Propose(doghot_rest::Proposal {
                id: "p".into(),
                tab: 4,
                expires_at_ms: 10,
                reason: "test".into(),
            }),
        ],
        &mut fake,
        -1,
    )
    .await
    .unwrap();
    assert_eq!(fake.0, ["freeze:2", "discard:3", "proposal:4"]);
}
