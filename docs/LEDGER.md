# Several coordinators and their ledger

Asked by Nicolas, 2026-12-25. A first draft in code: every sentence here in the present is built and
tested, and "Left" says what is not.

## Why

One coordinator is one machine: it can be down, and it carries every member. Several can each answer
everybody, but then they must not say two things of one name or one withdrawal. What they
agree on is a chain of blocks each of them keeps, checks and applies (`itsanas-ledger`,
`itsanas-coord/src/many`, `itsanas-coord/src/directory/chain.rs`).

## What goes through the chain, and what does not

| Through the chain, agreed on before the member is answered | Beside it, passed on a moment later |
| --- | --- |
| a name registered, an account deleted | where a machine answers, when it was last heard |
| a machine enrolled or withdrawn, an invitation | a sealed recovery blob, a bound address |
| the country a machine says it is in | the availability a machine declares, how many probes it answered |
| an operator's order: suspend, let in or remove a coordinator, invite only | |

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
  (`red_team_between_operators_nobodys_state_is_taken_unasked`). The operators' orders stay.
- **What another operator can do** is bounded: it holds no recovery blob and no address, what it says of
  a member counts only with the member's signature, never an older one nor that a machine is nowhere, and an
  order needs more than two thirds of them
  (`red_team_another_operator_makes_nothing_up_about_a_member`,
  `red_team_between_operators_one_alone_orders_nothing`).

- **What anybody can add is counted**: each block stays at every coordinator. An account enrols sixty machines an
  hour at one of them, changes its own entry sixty times and says sixty times where a machine is; accounts that
  begin are counted by address (`red_team_an_account_does_not_fill_the_ledger_with_its_own_entry`,
  `red_team_one_address_does_not_begin_accounts_without_end`), and another coordinator fills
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

`--identity` prints a coordinator's DEVICE. The one that founds is not removed.

**A member changes nothing.** A machine keeps the one coordinator it was set up with, asks that one once a
day who the others are, and keeps the list. Each machine begins at a different one, so the members spread
over them; one that does not answer is left for last for five minutes
(`red_team_a_machine_goes_on_with_another_coordinator_when_its_own_stops`). A machine of an older release
goes on with the one it knows. Coordinator protocol 4.

## Copies only in some countries

An account says where the copies others keep for it may be (`itsanas country`, Settings → "The copies of
your files"): anywhere, in its own country alone, or in the countries it picks, and never two of them in one
country if it asks so. It is a **fence**, where the zone (DESIGN) is a preference:

- a host outside is sent nothing, offered nothing and counted on for nothing;
- the account's own machines are never fenced;
- a record of it that is damaged lets nobody in, and nobody is let in while no coordinator answers about
  them (`red_team_the_fence_keeps_out_who_said_nothing_and_shuts_when_damaged`);
- copies already elsewhere stay until they are no longer needed.

A choice made on one machine holds on another from the pull that brings it
(`red_team_a_choice_of_countries_holds_from_the_pull_that_brings_it`), and a host lets no copy go that is the
only one in its country (`red_team_the_only_copy_in_a_country_is_not_let_go`).

**Which country a host is in** has two witnesses:

1. *What it says*, signed. By default the country of its clock's time zone; or one chosen by hand; or nothing
   (`itsanas country auto|off|PT`). A clock and an address that disagree say nothing, and the person is asked to
   choose (`red_team_a_clock_and_an_address_that_disagree_say_no_country`). It is said by machines that offer
   space alone, and changes at most once in 36 hours.
2. *Where the coordinator sees its address*, by the tables of the address registries given to it
   (`--address-countries`). An address counts once it has been in one country for 24 hours, the first one
   included, and one the tables do not know is in none: a VPN that moves is in none
   (`red_team_an_address_that_jumps_from_country_to_country_is_in_none`), nor is a range
   registered in a country that does not exist
   (`red_team_an_address_of_an_invented_country_is_in_none`).

The account chooses how sure it wants to be: hosts that say nothing are taken too; the host says so and nothing
says otherwise (the default); or the host says so and its address is there
(`red_team_the_country_of_a_host_is_believed_as_far_as_the_account_says`). Without tables no host reaches the
last. A machine rented in one country by somebody in another is in the first: neither witness says who owns it.

## Left

- A machine new to the network still needs one coordinator that is up; the list comes after.
- The address tables are files the operator renews by hand.
- What a coordinator refused is not remembered: asked again, it is looked at again.
- Between several operators, each coordinator looks at the machines that speak to it, and no other hears what it saw.
