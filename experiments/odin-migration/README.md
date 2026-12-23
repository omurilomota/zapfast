# Rust × Blood × Odin

O que a troca de linguagem traria ao ZapFast, medido. A
[especificação](SPEC.md) fixou casos e critérios antes; nada em `src/` foi
alterado, e a PoC em Blood está congelada.

## Resposta

**Continuar em Rust e encerrar a tentativa de migração**, como ficou
[decidido](../README.md). Pelos critérios da
especificação, nem Blood nem Odin é candidata, e o veredito foi o mesmo em sete
execuções no CI, em três tipos de máquina, dois Intel e um AMD. Falta repetir em
um PC de verdade: ver [Rodar](#rodar).

| Critério | Precisa | Blood | Odin |
|---|---|---|---|
| Ganhos nos 13 casos representativos | 8 | 4 a 5 | 2 |
| Perdas | 0 | 2 a 3 | 10 |
| Ganhos que poupam 1 ms por ação | 1 | 0 | 0 a 1 |
| Memória, 100 mil conversas ÷ Rust | até 1,2 | 0,65 a 0,66 | 1,11 a 1,12 |

O ganho de 1 ms do Odin apareceu em uma das sete, a mais lenta: 1,2 ms no
histórico de 1000 mensagens. É a busca linear pelo id, que um índice eliminaria
nas três linguagens; o ZapFast já usa um ao juntar páginas de mensagens.

**O gargalo é a serialização, não a linguagem nem a chamada C.** A chamada custa
cerca de 1 ns. Das voltas com 1000 conversas (878 µs em Rust), 626 µs são
decodificar JSON e 247 µs esperar o worker, que também codifica JSON. A mesma
pergunta entre duas threads Rust, sem JSON nem C ABI, leva **66 µs**: 13 vezes
menos que com a ponte em Rust e 10 vezes menos que com a ponte em Blood. O
ZapFast já funciona assim. Qualquer interface em outra linguagem começa pagando
essa ponte.

**A vantagem do Blood em decodificar é de um atributo do Serde.** O protocolo usa
`#[serde(tag = "type")]`, que copia o evento para uma árvore antes de
decodificá-lo. Lendo o tipo primeiro, como o Odin faz à mão, Rust leva 388 µs
contra 610 µs, e contra 521 µs do Blood.

## Medidas

Mediana de 3 passagens, cada uma com 3 rodadas de aquecimento e 15 medidas. As
28 somas de verificação foram iguais nas três linguagens. Execução de `023e65b`, em
um Xeon 6975P-C compartilhado; as de `e020d61`, em um Xeon 8573C, e `ef64e80`, em um
EPYC 9V74, deram proporções parecidas. **Negrito**: conta para a decisão.

| Caso | Rust | Blood | Odin | Blood ÷ Rust | Odin ÷ Rust |
|---|---:|---:|---:|---:|---:|
| **filtrar e ordenar 1000** | 11,8 µs | 27,6 µs | 29,5 µs | 2,34 | 2,50 |
| **filtrar e ordenar 10.000** | 146 µs | 526 µs | 322 µs | 3,61 | 2,21 |
| filtrar e ordenar 100.000 | 2,88 ms | 18,6 ms | 3,74 ms | 6,44 | 1,30 |
| **buscar em 1000** | 136 µs | 140 µs | 546 µs | 1,03 | 4,01 |
| **buscar em 10.000** | 1,40 ms | 1,48 ms | 5,65 ms | 1,05 | 4,04 |
| **inserir 1** | 2,97 µs | 0,63 µs | 6,02 µs | 0,21 | 2,03 |
| **inserir 100** | 56,6 µs | 73,4 µs | 57,6 µs | 1,30 | 1,02 |
| **atualizar 1** | 143 ns | 83 ns | 310 ns | 0,58 | 2,18 |
| **histórico de 100** | 149 µs | 154 µs | 89 µs | 1,03 | 0,60 |
| **histórico de 1000** | 1,18 ms | 1,36 ms | 0,87 ms | 1,15 | 0,73 |
| histórico de 10.000 | 96,7 ms | 74,7 ms | 52,9 ms | 0,77 | 0,55 |
| **decodificar 1 mensagem** | 951 ns | 572 ns | 2270 ns | 0,60 | 2,39 |
| **decodificar 1000 conversas** | 610 µs | 521 µs | 1472 µs | 0,85 | 2,41 |
| codificar 1000 conversas | 136 µs | 83 µs | 2071 µs | 0,61 | 15,2 |
| **ida e volta, 5 conversas** | 9,9 µs | 7,2 µs | 29,0 µs | 0,73 | 2,93 |
| **ida e volta, 1000 conversas** | 878 µs | 692 µs | 1657 µs | 0,79 | 1,89 |
| — pior P95 / P99 | 1,04 / 1,18 ms | 0,80 / 0,88 ms | 1,85 / 1,93 ms | | |
| fila cheia e depois lida | 5,4 ms | 3,3 ms | 11,5 ms | 0,62 | 2,14 |
| 1000 envios confirmados | 10,4 ms | 7,2 ms | 13,6 ms | 0,69 | 1,31 |

Com a fila cheia, a ponte recusou com `BUSY` e nenhuma resposta aceita faltou nem
mudou de ordem nas três. Os ganhos do Odin em histórico vêm da busca linear por
id, que um índice eliminaria em qualquer das três; é onde ela pesa que ele ganha.

A mesma janela sobre o mesmo worker, 980 × 620, em display virtual com OpenGL ou
Vulkan por software. Aqui se comparam **pilhas completas**:

| | Rust, egui | Blood, `pkg/ui` | Odin, microui + raylib |
|---|---:|---:|---:|
| Início até a janela visível | 67 ms | 28 ms | 58 ms |
| PSS em repouso, 5 conversas | 96,8 MB | 156,4 MB | 89,0 MB |
| PSS com 20.005 conversas | 131,3 MB | 286,1 MB | 113,6 MB |
| CPU em 30 s de repouso | 10 ms | < 10 ms | 20 ms |
| Despertares por segundo | 6 | 4 | 8 |
| Quadro sem GPU, P50 / pior P95 / pior P99 | 93 / 107 / 114 µs | 1581 / 1625 / 1705 µs | 52 / 61 / 65 µs |
| Binário | 13,3 MB | 2,2 MB | 7,8 MB |
| Bibliotecas dinâmicas | 3 | 27 | 9 |
| Build do benchmark e da janela | 141 s | 11 s, com cache | 24 s |

O quadro do egui ainda leva 20 µs em triângulos. Os três cabem com folga nos
16,7 ms de uma tela de 60 Hz. O início do ZapFast inteiro (173 ms, no
[experimento anterior](../blood-migration/BASELINE.md)) vem do que ele carrega a mais.

## Odin por dentro

| | Estado |
|---|---|
| `odin/zapfast` | Modelo, protocolo, estado e interface, sem janela. 23 testes, também com AddressSanitizer. |
| `odin/bridge` | A C ABI existente, sem mudança. 5 testes contra o worker Rust. |
| `odin/window` | raylib: lista, busca, filtros, histórico, envio, eventos do backend. |
| `odin/bench`, `rust`, `blood/zapfast_compare` | Os três lados da comparação. |

- **Portabilidade.** Linux: a janela foi aberta e usada com mouse e teclado do `xdotool`.
  Windows x64 e macOS arm64: os 28 testes passam e a janela é gerada, mas não foi
  aberta. Blood 0.0.19 não tem versão para Windows.
- **A interface perde muito.** O raylib não faz composição de texto: sem emoji,
  árabe, hindi ou chinês, nem fonte alternativa. Não há seleção de
  texto nas mensagens nem leitor de tela. O ZapFast tem tudo isso. O microui
  também limita cada quadro a 256 KiB de comandos, e a PoC mostra só as 200
  mensagens mais recentes.
- **Defeitos encontrados no `dev-2026-12`.** O campo de texto do microui fecha o
  programa na primeira tecla, porque ninguém define o alocador do histórico de
  desfazer; o Odin corrigiu em `c1aaac6d`, dois dias depois da versão. O microui
  ignora o clique de um ponteiro que acabou de chegar, e o raylib, pelo seu
  código, perde cliques mais curtos que um quadro. Os três foram contornados.
- **JSON.** `core:encoding/json` usa reflexão e não tem campos obrigatórios: um
  campo que falta vira zero.
- **Memória manual.** Cada `string` recebida tem um dono anotado à mão; o testador
  do Odin acusa vazamentos, o compilador não.

## O que isto não prova

- As máquinas são compartilhadas. As perdas do Odin, de 1,4 a 4 vezes, passam do
  ruído; os ganhos do Blood perto de 20% mudam de uma máquina para outra.
- A especificação foi escrita antes de qualquer número, mas enviada ao GitHub
  depois de um primeiro teste local só do Odin, sem comparação. Os critérios não
  mudaram.
- As variantes "ler o tipo primeiro" e "sem ponte" só existem em Rust e entraram
  depois da especificação, antes de haver resultados. Explicam; não contam.
- CPU sob carga não foi medida, só em repouso.
- `null_call` deu 0,3 ns no Blood em uma das máquinas e 1,45 ns na outra; não
  investiguei, porque nada depende disso.

## Rodar

Linux x86-64, com Rust, Clang 19 e as bibliotecas que o job `comparison` do
[workflow](../../.github/workflows/blood-migration.yml) instala. Odin
(`dev-2026-12`, commit `709b1cf`) e Blood são baixados com SHA-256 conferido.

```sh
experiments/odin-migration/scripts/run.sh                 # tudo
experiments/odin-migration/scripts/run.sh build bench compare   # só os tempos
```

O relatório vai para `target/results/report.md`. O script para no primeiro erro, e
a comparação é recusada se as três não derem o mesmo resultado. Num PC, feche os
outros programas e deixe-o na tomada.
