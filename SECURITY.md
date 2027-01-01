# Security Policy

## Status

ITSaNAS is pre-release and has had no external audit. **Do not use it for data
you cannot afford to lose or to leak.**

What exists and is tested: the cryptographic core, the local store, the sync
engine, the TLS transport and peer protocol, a synced folder, the coordinator
(directory, invitations, revocation distribution), storage challenges drawn in
an order a host cannot predict (`session::audit`) and repair (`session::repair`),
both run by the daemon's round. What remains open is listed, with its reasons,
in [docs/ROADMAP.md](docs/ROADMAP.md) ("Known ceilings"): among them, an audit
proves possession at the moment it is answered, and a pledge is a claim a host
checks against what it proves.

## Threat model

### The host is the adversary

Every machine storing your data is assumed hostile. It may:

- read every byte it stores, and keep it forever
- return corrupted, truncated, or stale bytes
- serve one chunk when asked for another
- lie about what it holds, or about its capacity
- collude with any number of other hosts

None of that may yield plaintext, and all of it must be detected. See
[docs/TESTING.md](docs/TESTING.md) — the tests asserting these attacks *fail*
are the ones that matter most.

### The coordinator is untrusted

It may lie about who exists, who is online, and what the node set is. It holds
no keys and no decryptable data. A compromised coordinator gets denial of
service and partition attempts, not data.

### A machine of your account is trusted with what you let it do

A machine can let the account's other machines change the space it offers and
pause it. It is off until somebody turns it on, on that machine; it opens no
port; nothing in it deletes or reads a file, and a pause it asks for ends within a day. A
withdrawn machine's asks are refused. What is left to somebody who holds one of
your machines unlocked: [docs/REMOTE-SETTINGS.md](docs/REMOTE-SETTINGS.md).

### Out of scope

- A compromised endpoint. If an attacker has your unlocked device, they have
  your data. Nothing in this design changes that.
- A machine withdrawn from the account keeps the account's key and the files it
  had: withdrawn, no other machine answers it, and nothing makes it forget. One
  that was stolen unlocked has read what it could.
- Traffic analysis. Object sizes, object counts and access timing are visible to
  a host. Hiding them requires padding and cover traffic, a deliberate non-goal
  for now.
- Offline guessing of a stolen recovery container. A verified email address
  makes a recovery through the coordinator need a mailed code as well as the
  passphrase; a copy of the coordinator's database is still attacked offline,
  against the passphrase and the Argon2id cost alone.
- Availability against a fully offline swarm. A device that keeps everything
  (`itsanas keep all`) can read your files with every other machine off; a device
  with a keep limit cannot read what it does not hold, and replication targets
  need peers.

## Transport

Every peer connection is TLS 1.3 with both ends authenticated by their device
key. Certificates are anonymous and regenerated on every start-up; identity is
proved one layer up, by each side signing the TLS session's exporter value
(`itsanas-tls`). A man in the middle who terminates TLS gets a different
exporter, so a captured proof is worthless to them and they cannot make their
own.

Consequences worth stating:

- There is no certificate authority, no certificate pinning and no X.509 parsing
  anywhere in the trusted path.
- An observer cannot correlate two connections by their certificates.

  **But local discovery is a separate matter, and it is weaker.** A node
  announcing itself on the local network broadcasts its device id in the clear,
  because the device id *is* the Ed25519 verifying key and nobody could check
  the signature without it. So somebody on two different networks — a café, then
  a hotel — can tell it is the same machine. What they cannot tell is *whose*:
  the account is carried as a fresh nonce and a hash keyed on a secret only
  the account's machines hold, not as the user id, so they cannot learn who
  owns it and cannot tell that two of your machines belong together -- which
  the version 1 beacon, one hash of the user id for ever, let them do. A machine
  still on version 1 is heard by upgraded ones but not recognised as yours
  until it is upgraded.
  Turn discovery off with `itsanas daemon --no-discovery` if even that is too
  much for the network you are on.
- A node answers any device that authenticates, including one it has never met —
  that is what lets anyone offer storage. Everything it can serve is sealed or
  signed, and it now knows *which* device it served.
- Dialling a peer pins the expected device id where one is known, so an address
  that resolves to the wrong machine is refused rather than trusted.

**Still visible to an observer:** that two ITSaNAS nodes are talking, when, and
roughly how much. Hiding that needs padding and cover traffic, which remains a
deliberate non-goal.

## Published test keys — not a vulnerability

The recovery phrases and private keys in [docs/TEST-USERS.md](docs/TEST-USERS.md)
are public **by design**, so anyone can reproduce the test suite. Those three
identities are refused by `itsanas_store::Store::open`, which calls
`itsanas_crypto::is_published_test_identity`. The fixtures themselves reach a
store only through `Store::open_for_testing`, a separate and deliberately
awkward constructor. Every layer added above the store must apply the same check
at its own entry point.

Please do not report them as a leak. Do report it if you find a path where a
node **accepts** one of them.

## Reporting a vulnerability

By email to `nicolas.girard.e@gmail.com`.

Or through **Report a vulnerability** on the repository's GitHub Security tab
(github.com/SigSegGit/itsanas), which keeps the report private.

Please include what you were able to do, not just what looks wrong. A working
proof of concept — a case where a host reads plaintext, forges a signed log
entry, or causes silent data loss — will be acted on quickly.

This is a spare-time project, so expect an acknowledgement within a week rather
than within hours. Please give a reasonable window before public disclosure.

## What counts as a critical finding

Anything that breaks one of these:

1. A host can read, or confirm a guess about, data it stores.
2. A host can modify stored data without detection.
3. An attacker can forge a signed operation-log entry or head record.
4. An identity can be recovered without the recovery phrase or the passphrase.
5. Data can be silently lost — a delete that destroys a concurrent edit, or a
   repair loop that drops the last replica.
6. A published test identity is accepted by a production node.
