# The test network: difficulty rule, ports, bootstrap entry, chain tag and peer options

**Status: built in the node, not yet released.** This note describes the
parts of the node for the Baryon test network (`baryon-testnet-mock`): the
difficulty rule and its switch, the legacy port, the bootstrap entry, the
chain tag, peer data kept in memory, the options `--no-bootstrap` and
`--evict-for-newcomers`, rehearsal builds, and the genesis gate of a
release. Code comments point here. Test coins have no value.

Upstream's networks (`main`, `testnet-<n>`, `testnet-mock`, `regtest`) keep
upstream's behaviour in every part. Their protocol names, bootstrap lists,
difficulty rules and log settings are unchanged, and they refuse the three
new options `--ephemeral-peer-data`, `--no-bootstrap` and
`--evict-for-newcomers`.

## 1. The difficulty rule and its switch

Each network has a difficulty rule (`DifficultyRule` in
`node/neptune-primitives/src/network.rs`). There are two variants:

- `Controller`: the difficulty controller alone. Each block's difficulty
  follows from its parent's difficulty and from the time between the two.
- `ResetToGenesis { interval }`: the controller, except that a block dated
  `interval` or more after its parent carries the genesis difficulty.

Upstream's main network and the Baryon main network use `Controller`.
`testnet-mock` resets after 1,176 s, twice the 588 s target interval.

The test network's rule is a switch: the constant
`BARYON_TESTNET_MOCK_DIFFICULTY_RULE`. Today it is the reset after 1,176 s.
Changing it is a one-line change.

Only a network with mock proofs may reset. The proven block program
recomputes the controller and has no reset branch. A test checks this for
every network.

**One function at three places.** Three parts of the node compute the
difficulty a block must carry:

- rule 0.e of block validation;
- the check of a block header against its parent, which runs when a peer
  announces a block and when a block extends the current tip;
- the guesser, which gives its block a difficulty before it searches.

All three call one function (`node/neptune-consensus/src/block/difficulty_rule.rs`),
so they cannot drift apart.

**Order of timestamps.** A block dated less than the minimum block time after
its parent is invalid (rule 0.d). The minimum is 100 ms on the test network.
The shared function gives such a block no difficulty at all. It compares the
timestamps as integers, before any arithmetic on them, because timestamps are
field elements and both their sum and their difference wrap around.

On the Baryon networks two more checks apply:

- The header check refuses a header dated less than the minimum block time
  after its parent. It also refuses a header dated more than 60 s ahead of
  the local clock, as full validation does (rule 0.g).
- The guesser dates its block at least the minimum block time after the
  parent. A parent may be dated up to 60 s ahead of the local clock; without
  this, every block found in that time would be invalid.

Upstream's networks keep upstream's header check and guesser.

**The switch changes the genesis block.** The genesis block of the test
network commits to the network's rules: the difficulty rule, a rules epoch,
the proof-of-work algorithm, the native constants of block validity and the
digests of the consensus programs (the list is in section 4). The commitment
is a Tip5 hash in the proof-of-work root of the genesis header. The genesis
block carries no work, so nothing else reads that field.

The rules epoch (`BARYON_RULES_EPOCH` in
`node/neptune-consensus/src/block/chain_tag.rs`) counts changes to rules that
nodes check natively and that neither a consensus program nor one of the
listed constants pins. It must be raised with every such change.

So a change of the switch, of a listed constant or of a consensus program, or
a raised epoch, gives the test network a new genesis block. A node then
refuses a data directory whose chain starts at the old genesis block. Without
this, a node upgraded in place would keep blocks made under the old rules,
and a new node syncing from the start would refuse them.

## 2. No legacy listener

Upstream nodes listen on TCP port 9798 for upstream's legacy peer protocol.
Nodes no longer dial that port; they connect over libp2p.

On the Baryon networks the node opens no legacy listener at all. Peers
connect over libp2p only: TCP port 9801 and QUIC on UDP port 9800.

- `--peer-port` has no effect there. The node says so in its log when
  `--peer-port` is set to a value other than the default 9798.
- The handshake names no legacy listen port.
- The RPC call `own_listen_address_for_peers` reports the libp2p TCP address,
  or nothing when the node accepts no incoming connections.

Upstream's networks keep the legacy listener. When they accept no incoming
connections, they keep upstream's stand-in listener on 127.0.0.1, which
refuses every connection.

## 3. The bootstrap entry and its peer id

A new node needs one address to join. The test network will have one
bootstrap entry: the seed node's IPv4 address, TCP port 9801, and the seed's
libp2p peer id:

```text
/ip4/<seed IPv4 address>/tcp/9801/p2p/<seed peer id>
```

The list is in `node/neptune-primitives/src/network.rs`
(`baryon_bootstrap_peers`). It is empty until the seed's key exists. A
rehearsal build compiles no entry (section 8). `neptune-cli genesis-info`
prints the entries a build holds (section 9).

**Pinning.** The peer id at the end of the address pins the key. libp2p
refuses a connection at that address from any other key. So whoever holds
the IP address, after a move of the server or on the path, cannot pose as the
seed.

**IPv4 and TCP only.** The node drops addresses that contain `::1` as a
string, so some IPv6 addresses would be dropped without a word. A second QUIC
entry for the same peer would open a duplicate connection. Peers learn the
seed's QUIC address through Identify.

**How the entry is dialed.** On the test network the entry is dialed much
like a `--peer` entry. The last two points below are where it differs:

- it is dialed at start and whenever the connection is lost;
- a failed dial is retried with the same back-off as `--peer` entries: two
  minutes, doubling up to one hour;
- when the node already has its maximum number of peers, the seed still gets
  its peer connection, one beyond the maximum. Unlike a `--peer` entry, it
  takes no other peer's place: the seed may still refuse the connection, and
  the node would then have lost a good peer for nothing;
- a connection to the seed that ends without a working peer connection, for
  instance because the seed is full or follows another chain, counts as a
  failure. After one such failure the node dials again at once; after more
  in a row it waits as after a failed dial.

So a node that a crowd of other peers keeps busy still returns to the seed,
and a seed that refuses it is not dialed again every 30 seconds.

**Addresses learned from peers are pinned too.** The address book holds what
peers report through Identify, under the peer id of each peer. On the Baryon
networks the node dials each such address with that peer id appended. A
dial reaches the same key or fails.

**Isolated runs.** With `--restrict-peers-to-list`, a node dials only its
`--peer` entries. On the Baryon networks it never dials the bootstrap entry
or the address book in that mode, also not when it has no connection.
`--no-bootstrap` leaves out the bootstrap entry only (section 6).

**The seed's key.** The key is a secret: whoever holds it can answer as the
seed. It holds no coins. If it ever leaks, a new key needs a new entry and a
new release. Nodes with the old entry then refuse the seed, until they
upgrade or are given the new address with `--peer`.

## 4. The chain tag

Nodes on the same network name but with another genesis block or other
rules cannot use each other's blocks. Without a tag, such a node connects
anyway, and is only punished once it sends a block that does not fit. The
chain tag keeps them apart when they connect.

**What it is.** The tag is 16 hexadecimal characters. It is taken from a
domain-separated Tip5 hash of:

- the network id;
- the genesis digest;
- the rules epoch;
- the difficulty rule's variant and parameter;
- the proof-of-work algorithm and, for RandomX, its key epoch length;
- the native constants of block validity: the genesis difficulty, the
  minimum block time, the target block interval and the 60 s limit on dating
  into the future;
- the digests of the consensus programs that every block's proof rests on:
  the transaction program (`SingleProof`), the network's variant of
  `PredecessorIsValid`, which checks the parent block, `KnowsMutatorSet`,
  `SwbfUpdateAggregation`, and the block program (`BlockProgram`), whose
  proof shows that the block's claims hold.

A change of any of these changes the tag. A changed consensus program or
constant changes it even if nobody raises the rules epoch. On the test
network the genesis block commits to the same inputs, apart from the genesis
digest itself (section 1). Upstream's networks have no tag.

**Where it goes.** On the Baryon networks:

- the Kademlia protocol is `/neptune/<network>/<tag>/kad/1.0.0`, so the
  distributed hash tables of different chains stay apart;
- the Identify protocol version is `/neptune/-<network>-<tag>`, and a peer
  with another one is disconnected;
- the handshake carries the tag at the end of its extra data, after the two
  flag characters and a `/`. A node refuses a peer whose tag differs or is
  missing. The handshake's layout is unchanged; the tag is part of an
  existing text field.

The tag sits behind the flags so that the flags keep their positions. A test
fails if upstream's code ever writes more than two flag characters, so that
the layout is reviewed before such a change is merged.

**What it is not.** The tag filters out honest nodes that run other rules or
another chain. It is not a security control. A peer states its tag itself
and can copy any public tag. Only the validation of blocks keeps a foreign
chain out.

**Upgrades.** Nodes of a release without the tag cannot connect to nodes of
a release with it on the Baryon networks. A release that changes the tag
needs every node to upgrade.

## 5. Peer data in memory (`--ephemeral-peer-data`)

By default a node keeps three kinds of peer data in its data directory:

- the address book, `network/address-book.json`: up to 1,000 peer ids, with
  the addresses each one announces, its agent and protocol versions, and when
  it was seen;
- the black list, `network/blacklist.json`: banned IP addresses and their
  ban times;
- the standing of each IP address that ran a peer connection, in the
  database `databases/banned_ips`.

The node reads the address book and the black list at start and writes them
at shutdown.

With `--ephemeral-peer-data`, which only the Baryon networks accept, none of
the three is read or written:

- The address book and the black list start empty, apart from the bans
  given with `--ban`, and they are not saved at shutdown. The black list
  forgets a ban once it has ended, at the next ban or within 30 seconds,
  and holds at most 10,000 bans; beyond that, the oldest is dropped.
- Standings stay in memory. Only negative ones are kept, for 48 hours after
  their last punishment, the length of a ban. At most 10,000 are kept;
  beyond that, the one punished longest ago is dropped. A peer in good
  standing therefore starts again at 0 when it returns.
- The node refuses to start while any of the three paths exists in its
  data directory, and names them. It would not read them, and they would
  stay on disk. The operator removes them; the node deletes nothing.

Everything else is unchanged. The node still writes its identity key
(`network/identity.key`), which a pinned peer id needs, its chain, its
wallet and its RPC cookie. Standings in memory, like those on disk, are kept
per single IP address.

The option is meant for the seed node, which sees more peers than any other
node. What it means for a user of the public test network is in the guide,
section 11 of [running-a-test-node.md](../running-a-test-node.md).

**Logs.** On the Baryon networks the node's fixed log settings show
Kademlia's errors only, and they no longer raise quinn-udp to its most
detailed level. `RUST_LOG` then sets quinn-udp's level like any other
crate's. quinn-udp's warnings name destination addresses. With
`--ephemeral-peer-data` the node therefore logs errors only unless
`RUST_LOG` sets another level; without the option the default stays at
info. Upstream's networks keep upstream's settings.

## 6. Skipping the bootstrap entry (`--no-bootstrap`)

With `--no-bootstrap`, which only the Baryon networks accept, a node neither
dials the bootstrap entries compiled into it nor keeps returning to them.
Its `--peer` entries and the peers in its address book are dialed as without
the option, and peer discovery goes on.

So the option keeps a node from dialing the seed on its own. It does not
isolate the node: a peer it connects to can still tell it the seed's
address. Runs that must reach nobody else use `--restrict-peers-to-list`
and their own `--peer` entries.

## 7. Room for newcomers (`--evict-for-newcomers`)

When all its peer slots are taken, a node gives a new peer no slot; the
connection then serves only peer discovery until it idles out. A crowd of
peers from a few address ranges could keep the seed full, so that new
nodes reach only that crowd. `--evict-for-newcomers`, which only the
Baryon networks accept, is meant for the seed against this.

When a peer that connected to the node has completed its handshake and every
peer slot is taken, the node may disconnect one peer for it:

- It counts the peers that hold a slot over a direct connection per address
  prefix: /24 for IPv4, /64 for IPv6, as the per-prefix connection limits
  count them.
- Only a peer that connected to this node over a direct connection may be
  disconnected. A `--peer` entry or a bootstrap entry never is.
- Of the prefix with the most peers among those that hold such a peer, it
  disconnects the peer connected the longest.
- It does so only if the newcomer's prefix, with the newcomer, would then
  hold fewer peers than that prefix without the peer it loses. So peers of
  one prefix never take each other's slots, and two prefixes never trade a
  slot back and forth.
- It does so at most once every 10 seconds, at most once every 10 minutes
  for newcomers of one prefix, and never for a newcomer reached through a
  relay only.

The newcomer's peer connection starts once the disconnected peer has left,
after at most 5 seconds.

Limits: an attacker with many prefixes can still take one slot every 10
seconds, and each of its prefixes one slot every 10 minutes. An IPv6 /48
holds 65,536 /64 prefixes.

## 8. Rehearsal builds

A launch of the test network can be rehearsed with a build made with the
cargo feature `rehearsal-genesis`. The feature is off by default, and no
release has it. Such a build needs the variable `BARYON_REHEARSAL_LAUNCH_MS`
at compile time: the rehearsal's launch date, in milliseconds since the
Unix epoch, as decimal digits. Without it, with it empty, with any other
character in it, or with the public test network's launch date in it, the
build fails.

On the test network, a rehearsal build:

- has the rehearsal's launch date, and so another genesis block and another
  chain tag, which keeps its nodes apart from the public test network's
  (section 4);
- compiles no bootstrap entry;
- keeps its data in a folder named `baryon-testnet-mock-rehearsal`. The
  network keeps its name everywhere else.

Other networks are unchanged in such a build. Its node logs an error line
at start, whatever the network, that begins `rehearsal genesis:`; its
`neptune-core --version` ends in `(rehearsal genesis)`, and its
`neptune-cli genesis-info` reports `rehearsal_build: yes`.

## 9. `genesis-info` and the release gate

`neptune-cli genesis-info [--network <network>]` runs without a node. Its
network is `baryon-testnet-mock` unless another is named. It prints what the
build compiles in, one `key: value` per line:

```text
network: baryon-testnet-mock
genesis_digest: <the genesis digest, in hex>
chain_tag: <the chain tag>
rehearsal_build: no
bootstrap: none
```

`chain_tag` is `none` on networks without a tag. There is one `bootstrap`
line per pinned bootstrap entry, or `bootstrap: none`. On upstream's
networks the line says `bootstrap: upstream's list, not shown`, because
their lists live elsewhere in the node.

The release packaging runs the packaged `neptune-cli genesis-info` for the
test network. It refuses the release unless:

- the genesis digest equals the one that the known-answer test in
  `node/neptune-consensus/src/block/premine.rs` pins for the test network;
- the build is not a rehearsal build;
- there is at least one bootstrap entry, and each has the form
  `/ip4/<address>/tcp/9801/p2p/<peer id>`, with a global unicast IPv4
  address (no loopback, private, shared, link-local, documentation,
  benchmarking, multicast or reserved one) and an Ed25519 peer id;
- the packaged `neptune-core --version` does not name a rehearsal build.

The release build names its two packages, so that no feature of another
package of the workspace is switched on.
