#!/usr/bin/env python3
"""Reads what run.sh measured, checks that the three versions computed the same
things, and applies the criteria of SPEC.md. Prints Markdown. Exits 1 when a
result differs or a case is missing."""

import statistics
import sys
from pathlib import Path

LANGUAGES = ["rust", "blood", "odin"]
COUNTED = [
    "filter_sort_1000", "filter_sort_10000", "search_1000", "search_10000",
    "insert_1", "insert_100", "update_1", "history_100", "history_1000",
    "json_decode_message", "json_decode_chats_1000", "rt_5", "rt_1000",
]  # fmt: skip
WIN = 0.8
RELEVANT_NS = 1_000_000
MEMORY_LIMIT = 1.2


def read(path):
    """Yields (kind, name, fields) of every line of one run."""
    for line in path.read_text().splitlines():
        kind, name, *fields = line.split("\t")
        yield kind, name, fields


def shown(ns):
    if ns < 1000:
        return f"{ns:.3g} ns"
    if ns < 1_000_000:
        return f"{ns / 1000:.3g} µs"
    return f"{ns / 1_000_000:.4g} ms"


def load(folder):
    """Medians of each pass in ns per run, percentiles, values and checksums."""
    passes = len(list(folder.glob("bench-*-rust.tsv")))
    medians, tails, values, sums = {}, {}, {}, {}
    for language in LANGUAGES:
        for number in range(1, passes + 1):
            for kind, name, fields in read(folder / f"bench-{number}-{language}.tsv"):
                key = (name, language)
                if kind == "case":
                    inner, checksum, rounds = fields
                    rounds = [int(ns) / int(inner) for ns in rounds.split(",")]
                    assert len(rounds) == 15, f"{key}: {len(rounds)} rounds"
                    scale = 1e6 if name == "null_call" else 1
                    medians.setdefault(key, []).append(statistics.median(rounds) / scale)
                    sums.setdefault(name, {}).setdefault(checksum, set()).add(language)
                elif kind == "latency":
                    p50, p95, p99 = map(int, fields[1:4])
                    medians.setdefault(key, []).append(p50)
                    tails.setdefault(key, []).append((p95, p99))
                elif kind == "value":
                    values.setdefault(key, []).append(int(fields[0]))
        for path in [folder / f"build-{language}.tsv", folder / f"window-{language}.tsv"]:
            if path.exists():
                for _, name, fields in read(path):
                    values.setdefault((name, language), []).append(int(fields[0]))
    return passes, medians, tails, values, sums


def verdict(rust, other):
    """The criterion of SPEC.md: a 20% margin, and no overlap between passes."""
    if statistics.median(other) <= WIN * statistics.median(rust) and max(other) < min(rust):
        saved = statistics.median(rust) - statistics.median(other)
        return "ganho relevante" if saved >= RELEVANT_NS else "ganho"
    if statistics.median(rust) <= WIN * statistics.median(other) and max(rust) < min(other):
        return "perda"
    return "empate"


def main():
    folder = Path(__file__).resolve().parent.parent / "target" / "results"
    passes, medians, tails, values, sums = load(folder)
    names = list(dict.fromkeys(name for name, _ in medians))
    shared = [n for n in names if all((n, language) in medians for language in LANGUAGES)]
    problems = [f"{n}: somas diferentes, {found}" for n, found in sums.items() if len(found) > 1]
    # The variants that exist to explain Rust's own numbers.
    explained = ("_by_tag", "_native", "_tessellate")
    problems += [f"{n}: falta em alguma linguagem" for n in names if n not in shared and not n.endswith(explained)]
    problems += [f"{n}: não foi medido" for n in COUNTED if n not in shared]
    if problems:
        print("COMPARAÇÃO RECUSADA\n" + "\n".join(problems))
        return 1

    print((folder / "machine.txt").read_text().strip(), f"\n\n{passes} passagens. {len(sums)} somas de verificação iguais nas três.\n")
    print("| Caso | Rust | Blood | Odin | Blood ÷ Rust | Odin ÷ Rust | Blood | Odin |\n|---|---:|---:|---:|---:|---:|---|---|")
    results = {language: {} for language in LANGUAGES}
    for name in shared:
        middle = {language: statistics.median(medians[name, language]) for language in LANGUAGES}
        row = [f"**{name}**" if name in COUNTED else name] + [shown(middle[language]) for language in LANGUAGES]
        row += [f"{middle[language] / middle['rust']:.2f}" for language in LANGUAGES[1:]]
        for language in LANGUAGES[1:]:
            results[language][name] = verdict(medians[name, "rust"], medians[name, language])
            row.append(results[language][name])
        print("| " + " | ".join(row) + " |")

    print("\nCauda, a pior passagem: P95 / P99.\n\n| Caso | Rust | Blood | Odin |\n|---|---:|---:|---:|")
    for name in shared:
        if (name, "rust") in tails:
            row = [" / ".join(shown(max(t[ix] for t in tails[name, language])) for ix in (0, 1)) for language in LANGUAGES]
            print(f"| {name} | " + " | ".join(row) + " |")

    print("\nSó Rust, para explicar os números acima.\n\n| Caso | Rust |\n|---|---:|")
    for name in names:
        if name not in shared:
            print(f"| {name} | {shown(statistics.median(medians[name, 'rust']))} |")

    print("\n| Valor | Rust | Blood | Odin |\n|---|---:|---:|---:|")
    for name in dict.fromkeys(name for name, _ in values):
        row = [f"{statistics.median(values[name, language]):,.0f}" if (name, language) in values else "?" for language in LANGUAGES]
        print(f"| {name} | " + " | ".join(row) + " |")

    print()
    for language in LANGUAGES[1:]:
        got = [results[language][name] for name in COUNTED]
        wins = sum(verdict.startswith("ganho") for verdict in got)
        memory = statistics.median(values["memory_100000_chats", language]) / statistics.median(values["memory_100000_chats", "rust"])
        checks = {
            f"ganha em {wins} de {len(COUNTED)} (precisa de 60%)": wins >= 0.6 * len(COUNTED),
            f"perde em {got.count('perda')} (precisa de 0)": "perda" not in got,
            f"ganhos relevantes: {got.count('ganho relevante')} (precisa de 1)": "ganho relevante" in got,
            f"memória {memory:.2f} vezes a de Rust (até {MEMORY_LIMIT})": memory <= MEMORY_LIMIT,
        }
        print(f"**{language.capitalize()}: {'candidata' if all(checks.values()) else 'não é candidata'}.** " + "; ".join(("✓ " if ok else "✗ ") + text for text, ok in checks.items()) + ".\n")
    return 0


sys.exit(main())
