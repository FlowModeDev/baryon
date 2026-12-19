# Emission arithmetic check

Design note of the Baryon repository; it describes the code of the commit it ships with.

`check_final.py` recomputes every number of `docs/design/emission.md` and
asserts each one: the cap and the halving heights and times (section 1), the
burn rate, the transaction weights and the burn bounds (section 2), the
emission pool's half-life, release times and steady states, and the simulated
pools under full and partial claims (section 3), the overflow bounds (3.3) and
the test vectors of section 6.1.

It is plain Python 3 with the standard library only (`math`), and it imports no
project code, so it checks the specification independently of the node. It
computes; it does not test the node. The node's own unit tests in
`node/neptune-consensus/src/block/emission.rs` check the same constants and
vectors against the Rust code.

Run it from this directory:

```
python3 -I check_final.py
```

Each line starts with `OK` or `FAIL`, followed by the name of the check and,
where useful, the computed number. The groups are headed `== 1. schedule and
cap`, `== 2. burn`, `== 3. pool`, `== 3.3 overflow bounds` and `== 6.1
vectors`, after the sections of the specification. The last line is `ALL OK`
when every check passes, and `SOME CHECKS FAILED` otherwise.

The simulation of section 3 (function `run`) steps through every block of 5
years at 588 s per block, so the script takes a few seconds.

Part of the Baryon project (https://github.com/FlowModeDev/baryon), under the
Apache License 2.0.
