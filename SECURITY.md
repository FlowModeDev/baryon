# Security policy

## Reporting a vulnerability

Report vulnerabilities privately through GitHub's private vulnerability
reporting: open the **Security** tab of
<https://github.com/FlowModeDev/baryon> and choose **Report a vulnerability**.
Only the maintainers see the report.

Do not open a public issue, pull request or discussion for a vulnerability.

This policy covers the whole repository; `node/SECURITY.md` points here.
Defects that are not specific to Baryon should also be reported to the upstream
maintainers listed below.

## What to include

- The component and the commit you tested.
- What an attacker can do, and under which conditions (network, node
  configuration, what the attacker controls).
- Steps to reproduce, or a test case, and the expected and actual behaviour.
- Logs or crafted inputs (blocks, transactions, peer messages), if any.
- Whether you have reported it to anyone else, and any disclosure date you have
  in mind.

## Scope

- The node (`node/`): networking, peer handling, synchronisation, the mempool,
  the RPC server, storage.
- The consensus programs (the Triton VM programs that prove transaction and
  block validity) and their native counterparts.
- The RandomX integration (`node/baryon-randomx/` and the proof-of-work rules
  that use it).
- The wallet: key derivation, note encryption, UTXO recovery, transaction
  building.
- The emission rules: the subsidy schedule, the fee burn and the emission pool.

If the defect is in Triton VM, tasm-lib, twenty-first, neptune-core or RandomX
itself, please also report it to their maintainers, through the channels those
projects publish:

- Triton VM: <https://github.com/TritonVM/triton-vm>
- tasm-lib: <https://github.com/TritonVM/tasm-lib>
- twenty-first: <https://github.com/Neptune-Crypto/twenty-first>
- neptune-core: <https://github.com/Neptune-Crypto/neptune-core>
- RandomX: <https://github.com/tevador/RandomX>

## What to expect

- The maintainers acknowledge a report and work with the reporter on a fix.
- Disclosure is coordinated: details are published once a fix is available, or
  at a date agreed with the reporter. Reporters are credited unless they ask
  not to be.
- There is no bug bounty.

## Current exposure

Only test networks exist. Their coins have no value and never convert into
coins of any later network. Reports are still wanted: every defect found now is
one that a main network will not have.
