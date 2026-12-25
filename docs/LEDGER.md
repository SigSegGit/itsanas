# Several coordinators, their ledger, and room for rent

Asked by Nicolas, 2026-12-25. A first draft in code: every sentence here in the present is built and
tested, and "Left" says what is not. **No money is real**: the ledger is founded as a rehearsal, written
so where it was begun, and it can never become a real one where it is.

## Why

One coordinator is one machine: it can be down, and it carries every member. Several can each answer
everybody, but then they must not say two things of one name, one withdrawal or one cent. What they
agree on is a chain of blocks each of them keeps, checks and applies (`itsanas-ledger`,
`itsanas-coord/src/many`, `itsanas-coord/src/directory/chain.rs`).

## What goes through the chain, and what does not

| Through the chain, agreed on before the member is answered | Beside it, passed on a moment later |
| --- | --- |
| a name registered, an account deleted | where a machine answers, when it was last heard |
| a machine enrolled or withdrawn, an invitation | a sealed recovery blob, a bound address |
| the country a machine says it is in | the availability a machine declares, how many probes it answered |
| an operator's order: suspend, let in or remove a coordinator, invite only | |
| offers, leases, counts, payments | |

A heartbeat changes nothing anybody disputes: only the latest matters (`directory/feed.rs`). A read is
answered from what the coordinator asked holds.

## How they agree

- **Rounds of two votes**, after Tendermint (`engine.rs`). One proposes; the others say they would take
  the block, then that they take it. A seat locks on what it took and writes its vow to disk before it
  speaks, so a restart cannot make it say another thing
  (`red_team_loss_delay_and_restarts_never_make_two_decisions`).
- **How many.** With one operator, more than half of the seats: three go on with one down. With several
  operators (`--several-operators`), more than two thirds, so that four go on with one that lies
  (`red_team_a_seat_that_says_two_things_never_makes_two_decisions`). Two seats gain nothing over one:
  both must be up. Sixteen at most.
- **Nothing to agree on, no block**: an idle network writes nothing.
- **While too few can reach each other** nobody registers and no machine is enrolled; everything known
  is still answered (`red_team_a_coordinator_alone_admits_nobody_and_still_answers`).
- **What names people does not stay.** Thirty days after its block, a registration, an enrolment or an
  invitation leaves the chain and only its mark stays: the chain still checks
  (`a_members_facts_leave_the_chain_and_it_still_checks`). A coordinator away for longer starts again
  from another's state, by itself with one operator and by `--join` between several
  (`red_team_between_operators_nobodys_state_is_taken_unasked`). The accounts of rented room and the operators' orders stay.
- **What another operator can do** is bounded: it holds no recovery blob and no address, what it says of
  a member counts only with the member's signature, never an older one nor that a machine is nowhere, and an
  order needs more than two thirds of them
  (`red_team_another_operator_makes_nothing_up_about_a_member`,
  `red_team_between_operators_one_alone_orders_nothing`).

- **What anybody can add is counted**: each block stays at every coordinator. An account enrols sixty machines an
  hour at one of them, a member begins 64 offers, leases or payments out a day, and another coordinator fills
  half of one's room for facts at most.
- **An answer that does not come within twelve seconds** may still go through. The same thing asked again on the
  same account is the same entry, done once
  (`red_team_what_is_asked_again_for_want_of_an_answer_is_done_once`).

## Running it

Each on a stopped coordinator:

```sh
itsanas-coordinator --found-chain one.example.org:9898      # the accounts it has come along
itsanas-coordinator --add-coordinator DEVICE@two.example.org:9898
itsanas-coordinator --join DEVICE@one.example.org:9898      # on the second, whose directory is empty
itsanas-coordinator --chain                                 # where this one is
```

`--identity` prints a coordinator's DEVICE. The one that founds is the cashier and is not removed.

**A member changes nothing.** A machine keeps the one coordinator it was set up with, asks that one once a
day who the others are, and keeps the list. Each machine begins at a different one, so the members spread
over them; one that does not answer is left for last for five minutes
(`red_team_a_machine_goes_on_with_another_coordinator_when_its_own_stops`). A machine of an older release
goes on with the one it knows. Coordinator protocol 4.

## Copies only in some countries

An account says in which countries its copies may be (`itsanas country --copies-in FR,PT`, Settings);
a machine says which one it is in (`itsanas country FR`), signed. It is a **fence**, where the zone (DESIGN) is a preference:

- a host outside, or that says nothing, is sent nothing, offered nothing and counted on for nothing;
- the account's own machines are never fenced;
- a record of it that is damaged lets nobody in, and nobody is let in while no coordinator answers about
  them (`red_team_the_fence_keeps_out_who_said_nothing_and_shuts_when_damaged`);
- copies already elsewhere stay where they are.

A host's country is what its owner says. Nothing measures it yet.

## Room for rent, in rehearsal

`itsanas market`, Settings → "Room for rent". Shown only where the coordinators keep a ledger.

1. A machine **offers** room at a price a terabyte a month, up to what it offers to everybody, with its country.
2. Somebody **rents** some of it for one to twelve periods of thirty days. The whole price is set aside at
   once, so a host is never owed what is not there.
3. The host gives that account the room, and the account's machines send copies there: real room, real
   copies (`red_team_an_account_that_offers_nothing_keeps_its_files_in_room_it_rents`).
4. After each period **both sides say what was kept**, each from its own count (ECONOMICS §6b). The lesser is
   paid, less the commission of the ledger; the rest comes back. A side silent for five days is settled
   without.
5. Either side **ends** it at any time: what was kept until then is paid.

Money goes in and out at the cashier alone, and between a member and the lease it holds. **There is no way to
send some to another member.** What came in equals at all times what members hold, plus the commission, plus
what went out (`red_team_no_sequence_of_entries_makes_or_loses_money`). Whole numbers throughout, in
millionths of a euro. In the rehearsal a payment is at most 100 € and an account holds at most 1,000 €; a
payment out is at least 25 €.

An offer from a country the account does not allow cannot be rented.

## Left

- A payment provider behind the cashier (`many/till.rs` is where it goes), and everything around it.
- Choosing an offer by more than price and country: measured availability, distance, how long it has served.
- A price that follows offer and demand.
- A check of the country a host says it is in.
- Room reserved: a machine that offers its space to everybody may be full when somebody rents it.
- A machine new to the network still needs one coordinator that is up; the list comes after.
- Moving the cashier to another coordinator.
