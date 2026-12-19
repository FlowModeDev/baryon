"""Checks every number of the Baryon emission specification
(docs/design/emission.md). Pure Python, standard library only, no project code.
Run: python3 -I check_final.py

Part of the Baryon project (https://github.com/FlowModeDev/baryon), under the
Apache License 2.0."""
import math

COIN = 4 * 10**30
H0 = 128 * COIN
G = 160_815
SECS = 588
YEAR = 365.25 * 86400
BPY = YEAR / SECS
MAX_NAU = 42_000_000 * COIN
I128_MAX = 2**127 - 1
K_SHIFT = 18
K = 1 << K_SHIFT
BETA = COIN >> 20
A0 = 1024
W_IN, W_OUT = 50, 5

ok_all = True


def check(name, cond, *vals):
    global ok_all
    ok_all &= bool(cond)
    print(("OK  " if cond else "FAIL"), name, *vals)


def H(n, off=0):
    return H0 >> min((n + off) // G, 127)


def cap(off=0):
    tot = (G - 1 - off) * H0
    g = 1
    while (H0 >> g) > 0:
        tot += G * (H0 >> g)
        g += 1
    return tot, g - 1


def M(h):
    tot, g = 0, 0
    while True:
        lo, hi = max(1, g * G), min(h, (g + 1) * G - 1)
        if lo > h:
            break
        tot += (hi - lo + 1) * (H0 >> min(g, 127))
        g += 1
    return tot


print("== 1. schedule and cap")
CAP, last = cap(0)
check("CAP", CAP == 164_674_047_999_999_999_999_999_999_999_994_049_845, CAP)
check("CAP = 321629*H0 - 5950155", CAP == 321_629 * H0 - 5_950_155)
check("CAP = 41168512 coins - 5950155 nau", CAP == 41_168_512 * COIN - 5_950_155)
check("popcount(5^30) = 37", bin(5**30).count("1") == 37)
check("upstream cap", cap(21310)[0] == 38_440_832 * COIN - 5_950_155)
check("last non-zero generation 108", last == 108 and (H0 >> 108) == 1 and (H0 >> 109) == 0)
check("MAX_NAU - CAP", MAX_NAU - CAP == 831_488 * COIN + 5_950_155)
check("i128 headroom", I128_MAX - CAP == 5_467_135_460_469_231_731_687_303_715_890_055_882,
      round((I128_MAX - CAP) / COIN))
check("generation years 2.996", abs(G * SECS / YEAR - 2.996) < 0.001, G * SECS / YEAR)
check("gen 108 start year 323.6", round(108 * G * SECS / YEAR, 1) == 323.6)
check("zero from 17528835 (year 326.6)", 109 * G == 17_528_835 and round(109 * G * SECS / YEAR, 1) == 326.6)
check("M(huge) == CAP", M(10**9) == CAP)
for yrs, share in [(1, 16.7), (3, 50.0), (6, 75.0), (10, 89.6), (20, 99.0), (30, 99.9)]:
    s = M(int(yrs * BPY)) / CAP * 100
    check(f"share after {yrs} y = {share}%", round(s, 1) == share, round(s, 2))
check("boundaries", H(1) == H0 and H(160_814) == H0 and H(160_815) == H0 // 2 and H(321_630) == H0 // 4)
check("upstream boundaries", H(139_504, 21310) == H0 and H(139_505, 21310) == H0 // 2)

print("== 2. burn")
check("beta = 2^12 * 5^30", BETA == 2**12 * 5**30 == 4096 * 931_322_574_615_478_515_625, BETA)
check("beta = 3,814,697,265,625,000,000,000,000", BETA == 3_814_697_265_625_000_000_000_000)
check("beta*A0 ~ 0.00098 coin", round(BETA * A0 / COIN, 5) == 0.00098)

# announcement estimates (2.6): generation ~350 words + 2 (size word, prefix), symmetric ~30 + 2
GEN, SYM = 352, 32
w_coinbase_gen = 2 * W_OUT + 1 + 2 * GEN       # solo, on-chain-generation
w_coinbase_sym = 2 * W_OUT + 1 + 2 * SYM       # solo, on-chain-symmetric
check("solo coinbase fits A0 (generation)", w_coinbase_gen <= A0, w_coinbase_gen)
check("solo coinbase fits A0 (symmetric)", w_coinbase_sym <= A0, w_coinbase_sym)
check("solo coinbase ~75 words (symmetric) and ~715 (generation)", w_coinbase_sym == 75 and w_coinbase_gen == 715)
check("one output with generation notification ~357 words", W_OUT + GEN == 357)
check("a generation notification burns ~0.00034 coin", round(BETA * GEN / COIN, 5) == 0.00034, BETA * GEN / COIN)
check("notifications are ~700 of 815 words", 2 * GEN == 704)
n3 = 3 * W_OUT + 1 + 3 * GEN
check("3 outputs with generation notifications exceed A0", n3 > A0, n3)
n_sym = (A0 - 1) // (W_OUT + SYM)
check("about 27 outputs with symmetric notifications fit A0", n_sym == 27, n_sym)
check("free allowance left by a generation solo coinbase ~310 words",
      A0 - w_coinbase_gen == 309, A0 - w_coinbase_gen)

w2 = 2 * W_IN + 2 * W_OUT + 1 + 2 * GEN        # 815
w2s = 2 * W_IN + 2 * W_OUT + 1 + GEN + SYM     # ~495
w1 = 1 * W_IN + 2 * W_OUT + 1 + 2 * GEN        # 765
w1s = 1 * W_IN + 2 * W_OUT + 1 + GEN + SYM     # ~445
check("w_ref 2-in = 815", w2 == 815)
check("w 2-in symmetric change ~500", 490 <= w2s <= 510, w2s)
check("w 1-in = 765", w1 == 765)
f = lambda w: BETA * w / COIN
check("2-in floor 0.00078 <= 0.001 relay min", f(w2) <= 0.001, round(f(w2), 6))
check("2-in symmetric floor 0.00047", round(f(w2s), 5) == 0.00047, round(f(w2s), 6))
check("1-in floor 0.00073 > 0.0005", round(f(w1), 5) == 0.00073 and f(w1) > 0.0005, round(f(w1), 6))
check("1-in floor is 46% above 0.0005", round(f(w1) / 0.0005 - 1, 2) == 0.46, round(f(w1) / 0.0005 - 1, 3))
check("single-proof floor 0.0004-0.0008 for normal transfers", 0.0004 <= f(w1s) and f(w2) <= 0.0008)
check("2-in floors 0.00047-0.00078", round(f(w2s),5)==0.00047 and round(f(w2),5)==0.00078)
check("1-in symmetric change floor 0.00042 <= 0.0005", f(w1s) <= 0.0005, round(f(w1s), 6))
r_lo, r_hi = 0.001 / 815, 0.001 / 500
check("F/w range 1.2e-6 .. 2.0e-6", round(r_lo, 7) == 1.2e-6 and r_hi == 2.0e-6, r_lo, r_hi)
p_lo = 2.0 ** math.floor(math.log2(r_lo))
p_hi = 2.0 ** math.floor(math.log2(r_hi))
check("largest power of two <= lower end is 2^-20", p_lo == 2**-20)
check("largest power of two <= upper end is 2^-19", p_hi == 2**-19)
check("2^-20 = 9.54e-7", round(2**-20, 9) == 9.54e-7)
# share of a fee: upgrader default (min_gobbling_fee 0.01, gobbling_fraction 0.6)
F_upg = 0.01 / 0.6
check("upgrader minimum fee ~0.0167", round(F_upg, 4) == 0.0167, F_upg)
w_upg = w2 + W_OUT + GEN   # upgrader adds one output and one announcement
check("burn is ~5% of 0.0167 before gobbling", round(f(w2) / F_upg, 2) == 0.05, round(f(w2) / F_upg, 3))
check("burn is ~7% of 0.0167 after gobbling (generation note)", round(f(w_upg) / F_upg, 2) == 0.07, round(f(w_upg) / F_upg, 3))
check("burn is ~78% of a 2-in fee of exactly 0.001", round(f(w2) / 0.001, 2) == 0.78)
# full block
for proof, expect in [(160_000, 0.80), (130_000, 0.83)]:
    b = BETA * (1_000_000 - proof - A0) / COIN
    check(f"full block burn with proof {proof} ~{expect}", round(b, 2) == expect, round(b, 4))
check("0.83 coin is under 0.7% of 128", 0.8287 / 128 < 0.007)

print("== 3. pool")
check("half-life 181,704 blocks = 3.39 y", round(K * math.log(2)) == 181_704 and round(K * math.log(2) * SECS / YEAR, 2) == 3.39)
check("54.1% left after a generation", round((1 - 1 / K) ** G * 100, 1) == 54.1)
check("K for one-generation half-life ~232,007.5", round(1 / (1 - 2 ** (-1 / G)), 1) == 232_007.5,
      1 / (1 - 2 ** (-1 / G)))
check("K=232,007 leaves 49.99992%", round((1 - 1 / 232_007) ** G * 100, 5) == 49.99992)
check("K*0.8 = 209,715 coins", round(K * 0.8) == 209_715)
max_b = BETA * (1_000_000 - 130_000 - A0) / COIN
check("max steady pool from burns ~217,000 coins", round(K * max_b, -3) == 217_000, K * max_b)
check("that is ~0.5% of the cap", round(K * max_b * COIN / CAP * 100, 1) == 0.5, K * max_b * COIN / CAP * 100)
mean_y = K * SECS / YEAR
check("mean return 4.9 y", round(mean_y, 1) == 4.9, mean_y)
for frac, yrs in [(0.5, 3.4), (0.9, 11.2), (0.99, 22.5)]:
    y = K * -math.log(1 - frac) * SECS / YEAR
    check(f"{int(frac*100)}% of a burn back in {yrs} y", round(y, 1) == yrs, y)
# 10 reference transfers per block plus the coinbase
w10 = 10 * w2 + 720
b10 = BETA * (w10 - A0) / COIN
check("10 transfers burn ~0.0075 coin per block", round(b10, 4) == 0.0075, b10)
check("~400 coins a year", round(b10 * BPY, -1) == 400, b10 * BPY)
check("~12,000 coins in 30 years", round(b10 * BPY * 30, -3) == 12_000, b10 * BPY * 30)
check("~0.03% of the cap", round(b10 * BPY * 30 * COIN / CAP * 100, 2) == 0.03)
check("steady pool at that load ~1,960 coins", round(K * b10, -1) == 1960, K * b10)
# higher beta
for mult, target in [(16, 0.012), (256, 0.2)]:
    check(f"reference floor at beta*{mult} ~{target}", round(f(w2) * mult, 3 if target < 0.1 else 1) == target,
          f(w2) * mult)
check("1 coin per block at 10 transfers needs x134 (2^7..2^8)", 2**7 < 1 / b10 < 2**8, 1 / b10)
check("10 coins per block in full blocks needs x12 (< 2^4)", 2**3 < 10 / max_b < 2**4, 10 / max_b)
# subsidy against burns
check("H at year 30 = 0.125", H(int(30 * BPY)) == H0 >> 10)
g15_year = 15 * G * SECS / YEAR
check("H < 0.0075 from generation 15, year ~44.9", (H0 >> 14) / COIN > b10 > (H0 >> 15) / COIN and round(g15_year, 1) == 44.9,
      g15_year)
check("H at year 63 ~0.00012 coin", round(H(int(62.5 * BPY)) / COIN, 5) == 0.00012, H(int(62.5 * BPY)) / COIN)


def run(years, burn, claim):
    P = 0
    cC = cB = cH = 0
    for n in range(1, int(years * BPY) + 1):
        h = H(n)
        r = P >> K_SHIFT
        c = h + r if claim == "full" else (h if claim == "H" else int((h + r) * claim))
        assert 0 <= c <= h + r
        P += h + burn - c
        assert 0 <= P <= CAP
        cC += c; cB += burn; cH += h
    assert cC - cB == cH - P
    return P, P >> K_SHIFT


P5, R5 = run(5, 0, 0.9)
check("90% claims: pool ~1.7M coins at year 5", round(P5 / COIN / 1e6, 1) == 1.7, P5 / COIN)
check("90% claims: release ~6.4 coins per block at year 5", round(R5 / COIN, 1) == 6.4, R5 / COIN)
PH, _ = run(5, int(b10 * COIN), "H")
check("claim only H: pool = all burns (5 y)", abs(PH / COIN - b10 * int(5 * BPY)) < 1e-6, PH / COIN)

print("== 3.3 overflow bounds")
w_max = W_IN * 2**14 + W_OUT * 2**14 + 1_000_000
check("w_max = 1,901,120 < 2^21", w_max == 1_901_120 and w_max < 2**21)
check("B_max = beta*w_max ~1.81 coins", round(BETA * w_max / COIN, 2) == 1.81)
check("beta*2^21 = 2 coins < 2^103 nau", BETA * 2**21 == 2 * COIN and 2 * COIN < 2**103)
check("CAP + H0 + B < 2^127 - 1", CAP + H0 + BETA * w_max < I128_MAX)
check("H + CAP>>18 ~285.05 coins", round((H0 + (CAP >> 18)) / COIN, 2) == 285.05)
check("CAP >> 18 ~157.05 coins", round((CAP >> 18) / COIN, 2) == 157.05, (CAP >> 18) / COIN)
# TASM: three u32 parts keep the field sum exact
p = 2**64 - 2**32 + 1
check("50*(2^32-1) + 5*(2^32-1) + (2^32-1) < 2^38 < p", 56 * (2**32 - 1) < 2**38 < p)
check("beta * (2^32-1) < 2^127 (u128 safe_mul with w' < 2^32 cannot overflow)", BETA * (2**32 - 1) < 2**127)

print("== 6.1 vectors")
P = 10 * COIN + 12_345
R = P >> 18
check("release vector", R == 152_587_890_625_000_000_000_000_000)
check("release of K-1 is 0, of K is 1", ((K - 1) >> 18) == 0 and (K >> 18) == 1)
B = BETA * (2024 - A0)
check("burn vector", B == 3_814_697_265_625_000_000_000_000_000)
C = H0 + R
check("coinbase vector", C == 512_000_152_587_890_625_000_000_000_000_000)
check("next pool vector", P + H0 + B - C == 40_003_662_109_375_000_000_000_000_012_345)
check("w=1025 burns exactly beta", BETA * (1025 - A0) == BETA and BETA == COIN >> 20)
check("P < K: 262,143 nau ~6.6e-26 coin", K - 1 == 262_143 and round((K - 1) / COIN, 27) == 6.6e-26)

print("\nALL OK" if ok_all else "\nSOME CHECKS FAILED")
