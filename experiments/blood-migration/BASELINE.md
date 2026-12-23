# Ambiente e medições

## Ambiente

O sandbox de desenvolvimento não alcança os servidores de release do GitHub, do
Rust nem do Debian. Tudo aqui rodou em runners `ubuntu-24.04` do GitHub (4 vCPU,
sem GPU) com Rust 1.98.0, Clang 19 e Blood 0.0.19 (`#5e13f0cd`).

## ZapFast sem alterações

Commit `2e8076d`, cache vazio:

| Comando | Saída | Duração |
|---|---|---|
| `cargo fmt --all --check` | 0 | 3 s |
| `cargo test --locked --all-targets` | 0: 2920 passaram, 0 falharam, 25 ignorados | 1401 s |
| `cargo build --locked --release` | 0 | 870 s |

## Mesmo trabalho em Rust e em Blood

`scripts/bench.sh`, commit `2d0c17b`, Intel Xeon 6975P-C. Mesmo worker, mesmos
dados, mesmo algoritmo, builds de release. Em microssegundos:

| Trabalho | Amostras | Rust mediana / p95 / p99 | Blood mediana / p95 / p99 |
|---|---|---|---|
| Comando e resposta, 5 conversas | 5000 | 11,3 / 21,4 / 25,5 | 8,4 / 8,9 / 13,5 |
| Comando e resposta, 1000 conversas | 500 | 1057 / 1074 / 1081 | 727 / 735 / 759 |
| Decodificar 1000 conversas (148 kB) | 500 | 735 / 744 / 752 | 391 / 399 / 411 |
| Ordenar 10 000 conversas | 200 | 212 / 222 / 228 | 502 / 510 / 517 |
| Buscar em 10 000 conversas | 200 | 566 / 591 / 595 | 538 / 558 / 581 |

Uma chamada vazia pela ABI leva 1 ns ou menos dos dois lados. Um quadro headless
da janela com 1000 conversas leva 1,4 ms em Blood (sem par em Rust).

- "Rust" é um cliente em Rust das mesmas funções C, não o ZapFast.
- A diferença ao decodificar pode vir do formato: o serde guarda em buffer enums
  com `tag` interno antes de decodificá-los. Não foi perfilado.
- Outra execução, num EPYC 7763, deu números maiores e a mesma ordem.

## Janelas

Mesma máquina, Xvfb, renderização por software, 980×620, 10 aberturas:

| | PoC em Blood | ZapFast `--demo` |
|---|---|---|
| Do exec à janela visível, mediana (mín–máx) | 26 ms (26–101) | 173 ms (159–1585) |
| Memória em repouso (PSS) | 154 MB | 141 MB |
| CPU em repouso, 10 s | 0,1% | 0,3% |
| Binário | 2,2 MB, mais `libwgpu_native.so` à parte | 89 MB |

**Esta tabela não é comparação de desempenho.** O PoC faz uma fração do que o
ZapFast faz, e cada um usa outro driver de software (Vulkan e OpenGL). Serve
para mostrar que o PoC, mesmo pequeno, não gasta menos memória.

## Polling

O adaptador não consulta o `Backend`: dorme até o `Waker` dele avisar. Um teste
confere que 50 avisos seguidos são ouvidos e que não há repetição sem fim.

Já o laço da janela consulta a ABI, a cada 250 ms em repouso e 15 ms enquanto
espera resposta. Medido no commit `5196519`,
num EPYC 9V74, em 30 s de repouso a janela inteira acordou 4,0 vezes por segundo
e usou 0,03% de CPU. O custo é a latência: um evento espontâneo espera até
250 ms para aparecer. Isso vem do intervalo; não foi cronometrado.

Não medido: GPU real, FPS, listas longas na janela, Wayland, consumo com conta.
