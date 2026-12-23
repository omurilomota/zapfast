# Baseline — Fase 0

## Ambiente desta sessão (2026-12-23)

- Host: Linux x86_64 (`e2b.local`), 2 vCPU, 3,8 GiB RAM, glibc
  desconhecida (não verificada — verificar com `ldd --version` ao
  montar o ambiente).
- Checkout: `/home/user/zapfast`, branch `arena/2d46270e-zapfast`,
  HEAD `010403fc964893f66a0ee3c8b28aa3360d9701ef` (2026-12-20),
  árvore limpa (`git status`).
- **Ausentes:** `blood`, `cargo`, `rustc`, `clang`. Presentes: `git`,
  `gh` 2.23.0, `python3` 3.11.2, `gcc`, `node`.
- Permissão: sem root (`apt-get` falhou em lock do dpkg).

## O que foi medido / executado

| Item | Resultado |
|---|---|
| Versões oficiais | ZapFast `v0.22.1` (2026-12-13); Blood `v0.0.19` (2026-12-22) — via `gh api`. |
| Clone de auditoria do Blood | `git clone --depth 1 https://github.com/anomalyco/blood /tmp/blood-audit` — OK, HEAD `06502eb`. |
| Download do binário Blood 0.0.19 | **FALHOU** — `gh release download` e `curl -L` redirecionam para `release-assets.githubusercontent.com` / `objects.githubusercontent.com` (fora do allowlist da sandbox: EOF/SSL). |
| `cargo test` / benchmarks do ZapFast | **Não executados** — sem `cargo`. Nenhum número é reivindicado. |
| `blood test` / `blood build` do PoC | **Não executados** — sem toolchain. O PoC está **não validado**. |

## Comandos para reproduzir quando a toolchain existir

```sh
# 1. Toolchain Blood 0.0.19 (Linux x86-64, Clang 19+)
curl -fsSLO https://github.com/anomalyco/blood/raw/HEAD/tools/install/install.sh
sh install.sh   # instala em ~/.blood; verificar SHA-256 em SHA256SUMS.txt
export PATH="$HOME/.blood/bin:$PATH" && blood --version   # deve ser 0.0.19

# 2. Renderer Linux (wgpu-native v29 + dev packages) — ver pkg/ui/README.md
#    Sem isso, apenas testes headless rodam; ui.run retorna 2.

# 3. PoC (Fase 1)
cd experiments/blood-migration/blood
blood load .
blood test zapfast_poc
blood check zapfast_poc && blood lint zapfast_poc
blood build zapfast_poc.main -o /tmp/zapfast-poc && /tmp/zapfast-poc

# 4. Baseline do ZapFast original (mesma máquina)
cargo test --quiet            # registrar duração e falhas pré-existentes
# benchmarks ignorados: cargo test -- --ignored catch_up_bench history_write_bench
```

Registrar em cada execução: commit, versão do compilador, hardware,
SO, comandos, mediana/p95 quando houver repetição, e limitações.
Se Blood for inferior em alguma métrica, registrar também.
