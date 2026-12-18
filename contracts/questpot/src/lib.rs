#![no_std]

//! questpot on Stellar: escrowed bounty pots.
//!
//! A poster opens a pot with a title, a reward per accepted finding and a
//! deadline, and escrows the money in this contract. Anyone may submit a
//! finding by publishing a hash of the write-up plus a URI where it can be
//! read. The poster accepts findings one at a time and the contract pays the
//! hunter straight out of that pot's escrow. Whatever is left when the poster
//! closes the pot goes back to the poster.
//!
//! This is a port of the Gno realm at github.com/bugshunter666/questpot. The
//! design and the invariants are the same. The two places it necessarily
//! differs are called out where they happen: escrow arrives as an explicit
//! transfer instead of a coin envelope, and the "direct user call" guard is
//! replaced by `require_auth` on the poster.
//!
//! The contract never treats its own token balance as a pot's budget. Every
//! payout is checked against that pot's `budget` field and decremented in the
//! same call, so a pot that runs dry cannot reach another pot's escrow, and
//! `close` refunds only what is left of its own.

use soroban_sdk::{contract, contracterror, contractimpl, contracttype, token, Address, Env, String};

/// A pot accepts findings and can be paid or closed.
const STATUS_OPEN: u32 = 0;
/// A pot has been closed and refunded. Nothing more can happen to it.
const STATUS_CLOSED: u32 = 1;

/// Ledgers close about every five seconds, so this is roughly one day.
const TTL_THRESHOLD: u32 = 17_280;
/// The host will not let an entry live longer than about 180 days.
const MAX_TTL_LEDGERS: u32 = 17_280 * 180;
/// A pot's deadline has to fit inside that window. A longer deadline would let
/// the pot's own entry be archived before the deadline it advertises.
const MAX_POT_SECONDS: u64 = 180 * 24 * 60 * 60;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    TitleRequired = 1,
    RewardNotPositive = 2,
    EscrowNotPositive = 3,
    RewardExceedsEscrow = 4,
    DeadlineNotFuture = 5,
    PotNotFound = 6,
    PotClosed = 7,
    DeadlinePassed = 8,
    UriRequired = 9,
    HashRequired = 10,
    NotPoster = 11,
    NoSuchFinding = 12,
    AlreadyPaid = 13,
    EscrowCannotCoverReward = 14,
    DeadlineTooLong = 15,
}

/// One escrowed bounty.
///
/// `budget` is the money still held for this pot, `paid` is what it has already
/// paid out. They are per pot on purpose: the contract's token balance is the
/// sum of every pot's budget, and a contract that trusted its balance would let
/// a second pot spend the first pot's coins.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Pot {
    pub id: u32,
    pub poster: Address,
    pub title: String,
    /// Paid per accepted finding.
    pub reward: i128,
    /// Still escrowed for this pot.
    pub budget: i128,
    /// Already paid out of this pot.
    pub paid: i128,
    /// Unix seconds. No new findings after this.
    pub deadline: u64,
    pub status: u32,
    pub findings: u32,
}

/// One submission against a pot. `hash` is the sha256 of the report body as
/// published, so the poster can check the file was not swapped after the fact.
/// An accepted finding is paid exactly once.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Finding {
    pub hunter: Address,
    pub uri: String,
    pub hash: String,
    pub accepted: bool,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataKey {
    /// The SEP-41 token every pot is escrowed in.
    Token,
    /// The id the next pot will get.
    NextId,
    /// How many pots have been opened.
    PotsCount,
    Pot(u32),
    Finding(u32, u32),
}

#[contract]
pub struct QuestPot;

#[contractimpl]
impl QuestPot {
    /// Binds the contract to one token. Every pot is escrowed and paid in it.
    pub fn __constructor(env: Env, token: Address) {
        env.storage().instance().set(&DataKey::Token, &token);
        env.storage().instance().set(&DataKey::NextId, &1u32);
        env.storage().instance().set(&DataKey::PotsCount, &0u32);
    }

    /// Opens a pot and escrows `escrow` from the poster into this contract.
    ///
    /// The Gno realm took the escrow from the transaction envelope and had to
    /// reject calls that were not direct user calls, because an intermediate
    /// realm could attach coins and spend them elsewhere. Here the escrow is an
    /// explicit `transfer` inside the same call: it either lands or the whole
    /// call fails, so there is no envelope to distrust. `poster.require_auth()`
    /// is what makes it the poster's own money.
    pub fn open(
        env: Env,
        poster: Address,
        title: String,
        reward: i128,
        deadline: u64,
        escrow: i128,
    ) -> Result<u32, Error> {
        // The instance entry holds the token address, the next id and the pot
        // count, so every state changing call keeps it alive first. If it
        // lapses, every call on the contract fails until someone restores it.
        bump_instance(&env);
        poster.require_auth();

        if title.is_empty() {
            return Err(Error::TitleRequired);
        }
        if reward <= 0 {
            return Err(Error::RewardNotPositive);
        }
        if escrow <= 0 {
            return Err(Error::EscrowNotPositive);
        }
        if reward > escrow {
            return Err(Error::RewardExceedsEscrow);
        }
        if deadline <= env.ledger().timestamp() {
            return Err(Error::DeadlineNotFuture);
        }
        if deadline > env.ledger().timestamp() + MAX_POT_SECONDS {
            return Err(Error::DeadlineTooLong);
        }

        token::TokenClient::new(&env, &Self::token(env.clone())).transfer(
            &poster,
            &env.current_contract_address(),
            &escrow,
        );

        let id: u32 = env
            .storage()
            .instance()
            .get(&DataKey::NextId)
            .unwrap_or(1u32);

        let pot = Pot {
            id,
            poster,
            title,
            reward,
            budget: escrow,
            paid: 0,
            deadline,
            status: STATUS_OPEN,
            findings: 0,
        };
        write_pot(&env, &pot, ttl_for_deadline(&env, deadline));

        env.storage().instance().set(&DataKey::NextId, &(id + 1));
        let count = Self::pots_count(env.clone());
        env.storage()
            .instance()
            .set(&DataKey::PotsCount, &(count + 1));
        bump_instance(&env);

        Ok(id)
    }

    /// Records a finding against an open pot.
    ///
    /// Anyone may submit, and the same hunter may submit more than once, but a
    /// finding can only be paid once.
    pub fn submit(
        env: Env,
        hunter: Address,
        id: u32,
        uri: String,
        hash: String,
    ) -> Result<u32, Error> {
        bump_instance(&env);
        hunter.require_auth();

        let mut pot = read_pot(&env, id)?;
        if pot.status != STATUS_OPEN {
            return Err(Error::PotClosed);
        }
        if env.ledger().timestamp() >= pot.deadline {
            return Err(Error::DeadlinePassed);
        }
        if uri.is_empty() {
            return Err(Error::UriRequired);
        }
        if hash.is_empty() {
            return Err(Error::HashRequired);
        }

        let index = pot.findings;
        let finding = Finding {
            hunter,
            uri,
            hash,
            accepted: false,
        };
        let extend_to = ttl_for_deadline(&env, pot.deadline);
        write_finding(&env, id, index, &finding, extend_to);

        pot.findings += 1;
        write_pot(&env, &pot, extend_to);

        Ok(index)
    }

    /// Pays the hunter of `index` out of this pot's escrow.
    ///
    /// Only the poster can accept, and only while the pot is open. The budget
    /// is checked and decremented in this same call, which is what keeps one
    /// pot out of another pot's money.
    pub fn accept(env: Env, poster: Address, id: u32, index: u32) -> Result<(), Error> {
        bump_instance(&env);
        poster.require_auth();

        let mut pot = read_pot(&env, id)?;
        if poster != pot.poster {
            return Err(Error::NotPoster);
        }
        if pot.status != STATUS_OPEN {
            return Err(Error::PotClosed);
        }
        if index >= pot.findings {
            return Err(Error::NoSuchFinding);
        }

        let mut finding = read_finding(&env, id, index)?;
        if finding.accepted {
            return Err(Error::AlreadyPaid);
        }
        if pot.budget < pot.reward {
            return Err(Error::EscrowCannotCoverReward);
        }

        finding.accepted = true;
        pot.budget -= pot.reward;
        pot.paid += pot.reward;

        // State first, transfer last: the payment is the only thing that can
        // fail on a token, and by then the books already say it happened.
        let extend_to = ttl_for_deadline(&env, pot.deadline);
        write_finding(&env, id, index, &finding, extend_to);
        write_pot(&env, &pot, extend_to);

        token::TokenClient::new(&env, &Self::token(env.clone())).transfer(
            &env.current_contract_address(),
            &finding.hunter,
            &pot.reward,
        );
        bump_instance(&env);

        Ok(())
    }

    /// Ends the pot and returns whatever is left in its escrow to the poster.
    ///
    /// It can be called at any time by the poster. The deadline only stops new
    /// findings from arriving; it does not force the pot open.
    pub fn close(env: Env, poster: Address, id: u32) -> Result<i128, Error> {
        bump_instance(&env);
        poster.require_auth();

        let mut pot = read_pot(&env, id)?;
        if poster != pot.poster {
            return Err(Error::NotPoster);
        }
        if pot.status != STATUS_OPEN {
            return Err(Error::PotClosed);
        }

        let remainder = pot.budget;
        pot.budget = 0;
        pot.status = STATUS_CLOSED;
        write_pot(&env, &pot, ttl_for_deadline(&env, pot.deadline));

        if remainder > 0 {
            token::TokenClient::new(&env, &Self::token(env.clone())).transfer(
                &env.current_contract_address(),
                &pot.poster,
                &remainder,
            );
        }
        bump_instance(&env);

        Ok(remainder)
    }

    // ----- read only -----

    /// The token every pot is escrowed in.
    pub fn token(env: Env) -> Address {
        env.storage().instance().get(&DataKey::Token).unwrap()
    }

    /// How many pots have been opened.
    pub fn pots_count(env: Env) -> u32 {
        env.storage()
            .instance()
            .get(&DataKey::PotsCount)
            .unwrap_or(0u32)
    }

    /// One pot, with its current budget and paid totals.
    pub fn pot(env: Env, id: u32) -> Result<Pot, Error> {
        read_pot(&env, id)
    }

    /// How many findings a pot has received.
    pub fn findings_count(env: Env, id: u32) -> Result<u32, Error> {
        Ok(read_pot(&env, id)?.findings)
    }

    /// One finding.
    pub fn finding(env: Env, id: u32, index: u32) -> Result<Finding, Error> {
        read_finding(&env, id, index)
    }

    /// The money still escrowed for a pot.
    pub fn budget(env: Env, id: u32) -> Result<i128, Error> {
        Ok(read_pot(&env, id)?.budget)
    }

    /// The money a pot has already paid out.
    pub fn paid(env: Env, id: u32) -> Result<i128, Error> {
        Ok(read_pot(&env, id)?.paid)
    }

    /// Whether a finding has been paid.
    pub fn is_accepted(env: Env, id: u32, index: u32) -> Result<bool, Error> {
        Ok(read_finding(&env, id, index)?.accepted)
    }

    /// The hunter of a finding.
    pub fn hunter(env: Env, id: u32, index: u32) -> Result<Address, Error> {
        Ok(read_finding(&env, id, index)?.hunter)
    }
}

fn read_pot(env: &Env, id: u32) -> Result<Pot, Error> {
    env.storage()
        .persistent()
        .get(&DataKey::Pot(id))
        .ok_or(Error::PotNotFound)
}

fn write_pot(env: &Env, pot: &Pot, extend_to: u32) {
    let key = DataKey::Pot(pot.id);
    env.storage().persistent().set(&key, pot);
    env.storage()
        .persistent()
        .extend_ttl(&key, TTL_THRESHOLD, extend_to);
}

/// How long a pot's entries have to live: until its own deadline, plus a day of
/// slack, and never past what the host allows.
fn ttl_for_deadline(env: &Env, deadline: u64) -> u32 {
    let seconds = deadline.saturating_sub(env.ledger().timestamp());
    let ledgers = (seconds / 5) as u32 + TTL_THRESHOLD;
    ledgers.min(MAX_TTL_LEDGERS)
}

fn read_finding(env: &Env, id: u32, index: u32) -> Result<Finding, Error> {
    env.storage()
        .persistent()
        .get(&DataKey::Finding(id, index))
        .ok_or(Error::NoSuchFinding)
}

fn write_finding(env: &Env, id: u32, index: u32, finding: &Finding, extend_to: u32) {
    let key = DataKey::Finding(id, index);
    env.storage().persistent().set(&key, finding);
    env.storage()
        .persistent()
        .extend_ttl(&key, TTL_THRESHOLD, extend_to);
}

fn bump_instance(env: &Env) {
    env.storage()
        .instance()
        .extend_ttl(TTL_THRESHOLD, MAX_TTL_LEDGERS);
}

#[cfg(test)]
mod test;
