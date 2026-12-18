extern crate std;

use super::*;
use soroban_sdk::{
    testutils::{Address as _, Ledger as _},
    token, Address, Env, String,
};

const ONE: i128 = 1_000_0000; // 1 XLM in stroops

struct Setup<'a> {
    env: Env,
    client: QuestPotClient<'a>,
    token: Address,
}

fn setup() -> Setup<'static> {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(1_000);

    let admin = Address::generate(&env);
    let asset = env.register_stellar_asset_contract_v2(admin);
    let token = asset.address();
    let contract_id = env.register(QuestPot, (&token,));

    Setup {
        client: QuestPotClient::new(&env, &contract_id),
        token,
        env,
    }
}

impl Setup<'_> {
    fn mint(&self, to: &Address, amount: i128) {
        token::StellarAssetClient::new(&self.env, &self.token).mint(to, &amount);
    }

    fn balance(&self, of: &Address) -> i128 {
        token::TokenClient::new(&self.env, &self.token).balance(of)
    }

    fn text(&self, s: &str) -> String {
        String::from_str(&self.env, s)
    }
}

#[test]
fn open_escrows_the_money_and_counts_the_pot() {
    let s = setup();
    let poster = Address::generate(&s.env);
    s.mint(&poster, 10 * ONE);

    let id = s
        .client
        .open(&poster, &s.text("tavern review"), &(1 * ONE), &2_000u64, &(5 * ONE));

    assert_eq!(id, 1);
    assert_eq!(s.client.pots_count(), 1);

    let pot = s.client.pot(&id);
    assert_eq!(pot.poster, poster);
    assert_eq!(pot.reward, ONE);
    assert_eq!(pot.budget, 5 * ONE);
    assert_eq!(pot.paid, 0);
    assert_eq!(pot.status, STATUS_OPEN);
    assert_eq!(pot.findings, 0);
    assert_eq!(pot.deadline, 2_000);

    // The poster's money left their account and sits in the contract.
    assert_eq!(s.balance(&poster), 5 * ONE);
    assert_eq!(s.balance(&s.client.address), 5 * ONE);
}

#[test]
fn ids_keep_increasing_across_pots() {
    let s = setup();
    let poster = Address::generate(&s.env);
    s.mint(&poster, 10 * ONE);

    let a = s
        .client
        .open(&poster, &s.text("a"), &ONE, &2_000u64, &(2 * ONE));
    let b = s
        .client
        .open(&poster, &s.text("b"), &ONE, &2_000u64, &(2 * ONE));

    assert_eq!(a, 1);
    assert_eq!(b, 2);
    assert_eq!(s.client.pots_count(), 2);
}

#[test]
fn submit_records_a_finding_for_anyone() {
    let s = setup();
    let poster = Address::generate(&s.env);
    let hunter = Address::generate(&s.env);
    s.mint(&poster, 10 * ONE);

    let id = s
        .client
        .open(&poster, &s.text("pot"), &ONE, &2_000u64, &(2 * ONE));

    let index = s
        .client
        .submit(
            &hunter,
            &id,
            &s.text("https://example.com/report.md"),
            &s.text("sha256:9f2b"),
        );

    assert_eq!(index, 0);
    assert_eq!(s.client.findings_count(&id), 1);

    let f = s.client.finding(&id, &0);
    assert_eq!(f.hunter, hunter);
    assert_eq!(f.uri, s.text("https://example.com/report.md"));
    assert_eq!(f.hash, s.text("sha256:9f2b"));
    assert!(!f.accepted);

    // Same hunter may submit again; findings are independent.
    let second = s
        .client
        .submit(&hunter, &id, &s.text("https://example.com/two.md"), &s.text("sha256:aa"));
    assert_eq!(second, 1);
    assert_eq!(s.client.findings_count(&id), 2);
}

#[test]
fn accept_pays_the_hunter_exactly_once() {
    let s = setup();
    let poster = Address::generate(&s.env);
    let hunter = Address::generate(&s.env);
    s.mint(&poster, 10 * ONE);

    let id = s
        .client
        .open(&poster, &s.text("pot"), &(2 * ONE), &2_000u64, &(5 * ONE));
    s.client
        .submit(&hunter, &id, &s.text("uri"), &s.text("hash"));

    s.client.accept(&poster, &id, &0);

    assert_eq!(s.balance(&hunter), 2 * ONE);
    assert_eq!(s.client.budget(&id), 3 * ONE);
    assert_eq!(s.client.paid(&id), 2 * ONE);
    assert!(s.client.is_accepted(&id, &0));
    assert_eq!(s.client.hunter(&id, &0), hunter);

    // A finding is paid once.
    let err = s.client.try_accept(&poster, &id, &0).unwrap_err().unwrap();
    assert_eq!(err, Error::AlreadyPaid);
    assert_eq!(s.balance(&hunter), 2 * ONE);
}

#[test]
fn one_pot_cannot_spend_another_pots_escrow() {
    let s = setup();
    let poster = Address::generate(&s.env);
    let hunter = Address::generate(&s.env);
    s.mint(&poster, 10 * ONE);

    // Pot 1 has exactly one reward in it; pot 2 holds a separate escrow.
    let one = s
        .client
        .open(&poster, &s.text("drained"), &ONE, &2_000u64, &(1 * ONE));
    let two = s
        .client
        .open(&poster, &s.text("untouched"), &ONE, &2_000u64, &(3 * ONE));

    s.client.submit(&hunter, &one, &s.text("u1"), &s.text("h1"));
    s.client.submit(&hunter, &one, &s.text("u2"), &s.text("h2"));

    // Drain pot 1 completely.
    s.client.accept(&poster, &one, &0);
    assert_eq!(s.client.budget(&one), 0);

    // A second payout from pot 1 is refused even though the contract still
    // holds pot 2's money.
    let err = s.client.try_accept(&poster, &one, &1).unwrap_err().unwrap();
    assert_eq!(err, Error::EscrowCannotCoverReward);

    // Pot 2 is untouched and still pays.
    assert_eq!(s.client.budget(&two), 3 * ONE);
    s.client.submit(&hunter, &two, &s.text("u3"), &s.text("h3"));
    s.client.accept(&poster, &two, &0);
    assert_eq!(s.client.budget(&two), 2 * ONE);
    assert_eq!(s.balance(&hunter), 2 * ONE);

    // The contract's balance is exactly the sum of what the pots still hold.
    assert_eq!(s.balance(&s.client.address), 2 * ONE);
}

#[test]
fn close_refunds_only_the_remainder() {
    let s = setup();
    let poster = Address::generate(&s.env);
    let hunter = Address::generate(&s.env);
    s.mint(&poster, 10 * ONE);

    let id = s
        .client
        .open(&poster, &s.text("pot"), &(2 * ONE), &2_000u64, &(5 * ONE));
    s.client.submit(&hunter, &id, &s.text("u1"), &s.text("h1"));
    s.client.accept(&poster, &id, &0);

    assert_eq!(s.balance(&poster), 5 * ONE);

    let refunded = s.client.close(&poster, &id);
    assert_eq!(refunded, 3 * ONE);
    assert_eq!(s.balance(&poster), 8 * ONE);
    assert_eq!(s.client.budget(&id), 0);
    assert_eq!(s.client.pot(&id).status, STATUS_CLOSED);
    assert_eq!(s.balance(&s.client.address), 0);
}

#[test]
fn a_closed_pot_takes_no_more_findings_or_payments() {
    let s = setup();
    let poster = Address::generate(&s.env);
    let hunter = Address::generate(&s.env);
    s.mint(&poster, 10 * ONE);

    let id = s
        .client
        .open(&poster, &s.text("pot"), &ONE, &2_000u64, &(2 * ONE));
    s.client.submit(&hunter, &id, &s.text("u1"), &s.text("h1"));
    s.client.close(&poster, &id);

    let err = s
        .client
        .try_submit(&hunter, &id, &s.text("u2"), &s.text("h2"))
        .unwrap_err().unwrap();
    assert_eq!(err, Error::PotClosed);

    let err = s.client.try_accept(&poster, &id, &0).unwrap_err().unwrap();
    assert_eq!(err, Error::PotClosed);

    let err = s.client.try_close(&poster, &id).unwrap_err().unwrap();
    assert_eq!(err, Error::PotClosed);
}

#[test]
fn the_deadline_stops_new_findings_but_not_the_poster() {
    let s = setup();
    let poster = Address::generate(&s.env);
    let hunter = Address::generate(&s.env);
    s.mint(&poster, 10 * ONE);

    let id = s
        .client
        .open(&poster, &s.text("pot"), &ONE, &1_500u64, &(2 * ONE));
    s.client.submit(&hunter, &id, &s.text("u1"), &s.text("h1"));

    s.env.ledger().set_timestamp(1_500);
    let err = s
        .client
        .try_submit(&hunter, &id, &s.text("u2"), &s.text("h2"))
        .unwrap_err().unwrap();
    assert_eq!(err, Error::DeadlinePassed);

    // A finding that arrived before the deadline can still be paid after it.
    s.client.accept(&poster, &id, &0);
    assert_eq!(s.balance(&hunter), ONE);
}

#[test]
fn only_the_poster_can_accept_or_close() {
    let s = setup();
    let poster = Address::generate(&s.env);
    let stranger = Address::generate(&s.env);
    let hunter = Address::generate(&s.env);
    s.mint(&poster, 10 * ONE);

    let id = s
        .client
        .open(&poster, &s.text("pot"), &ONE, &2_000u64, &(2 * ONE));
    s.client.submit(&hunter, &id, &s.text("u1"), &s.text("h1"));

    let err = s
        .client
        .try_accept(&stranger, &id, &0)
        .unwrap_err().unwrap();
    assert_eq!(err, Error::NotPoster);

    let err = s.client.try_close(&stranger, &id).unwrap_err().unwrap();
    assert_eq!(err, Error::NotPoster);

    // Nothing moved.
    assert_eq!(s.client.budget(&id), 2 * ONE);
    assert_eq!(s.balance(&hunter), 0);
}

#[test]
fn open_rejects_bad_parameters() {
    let s = setup();
    let poster = Address::generate(&s.env);
    s.mint(&poster, 10 * ONE);

    let err = s
        .client
        .try_open(&poster, &s.text(""), &ONE, &2_000u64, &(2 * ONE))
        .unwrap_err().unwrap();
    assert_eq!(err, Error::TitleRequired);

    let err = s
        .client
        .try_open(&poster, &s.text("t"), &0, &2_000u64, &(2 * ONE))
        .unwrap_err().unwrap();
    assert_eq!(err, Error::RewardNotPositive);

    let err = s
        .client
        .try_open(&poster, &s.text("t"), &ONE, &2_000u64, &0)
        .unwrap_err().unwrap();
    assert_eq!(err, Error::EscrowNotPositive);

    // The reward cannot exceed the escrow.
    let err = s
        .client
        .try_open(&poster, &s.text("t"), &(3 * ONE), &2_000u64, &(2 * ONE))
        .unwrap_err().unwrap();
    assert_eq!(err, Error::RewardExceedsEscrow);

    // The deadline must be in the future.
    let err = s
        .client
        .try_open(&poster, &s.text("t"), &ONE, &1_000u64, &(2 * ONE))
        .unwrap_err().unwrap();
    assert_eq!(err, Error::DeadlineNotFuture);

    assert_eq!(s.client.pots_count(), 0);
    assert_eq!(s.balance(&poster), 10 * ONE);
}

#[test]
fn submit_rejects_empty_uri_or_hash() {
    let s = setup();
    let poster = Address::generate(&s.env);
    let hunter = Address::generate(&s.env);
    s.mint(&poster, 10 * ONE);

    let id = s
        .client
        .open(&poster, &s.text("pot"), &ONE, &2_000u64, &(2 * ONE));

    let err = s
        .client
        .try_submit(&hunter, &id, &s.text(""), &s.text("h"))
        .unwrap_err().unwrap();
    assert_eq!(err, Error::UriRequired);

    let err = s
        .client
        .try_submit(&hunter, &id, &s.text("u"), &s.text(""))
        .unwrap_err().unwrap();
    assert_eq!(err, Error::HashRequired);
}

#[test]
fn unknown_pots_and_findings_are_reported() {
    let s = setup();
    let poster = Address::generate(&s.env);
    s.mint(&poster, 10 * ONE);

    let err = s.client.try_pot(&9).unwrap_err().unwrap();
    assert_eq!(err, Error::PotNotFound);

    let id = s
        .client
        .open(&poster, &s.text("pot"), &ONE, &2_000u64, &(2 * ONE));

    let err = s.client.try_finding(&id, &0).unwrap_err().unwrap();
    assert_eq!(err, Error::NoSuchFinding);

    let err = s
        .client
        .try_accept(&poster, &id, &0)
        .unwrap_err().unwrap();
    assert_eq!(err, Error::NoSuchFinding);
}

#[test]
fn a_deadline_longer_than_the_host_allows_is_rejected() {
    let s = setup();
    let poster = Address::generate(&s.env);
    s.mint(&poster, 10 * ONE);

    // 181 days from the ledger time of 1,000.
    let too_far = 1_000 + 181 * 24 * 60 * 60;
    let err = s
        .client
        .try_open(&poster, &s.text("t"), &ONE, &too_far, &(2 * ONE))
        .unwrap_err().unwrap();
    assert_eq!(err, Error::DeadlineTooLong);

    // Exactly 180 days is still allowed.
    let edge = 1_000 + 180 * 24 * 60 * 60;
    let id = s
        .client
        .open(&poster, &s.text("t"), &ONE, &edge, &(2 * ONE))
        ;
    assert_eq!(s.client.pot(&id).deadline, edge);
}

#[test]
fn a_pot_still_works_long_after_it_was_opened() {
    let s = setup();
    let poster = Address::generate(&s.env);
    let hunter = Address::generate(&s.env);
    s.mint(&poster, 10 * ONE);

    let id = s
        .client
        .open(&poster, &s.text("quiet pot"), &ONE, &(1_000 + 60 * 24 * 60 * 60), &(2 * ONE))
        ;

    // Sixty days later, well past the one day threshold, submit and accept
    // still work because the entries live until the pot's own deadline.
    s.env.ledger().set_timestamp(1_000 + 60 * 24 * 60 * 60 - 10);
    s.client
        .submit(&hunter, &id, &s.text("u1"), &s.text("h1"))
        ;
    s.client.accept(&poster, &id, &0);
    assert_eq!(s.balance(&hunter), ONE);
}
