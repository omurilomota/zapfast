# Experimentos: trocar Rust por Blood ou Odin?

**Decisão de 23/12/2026: o ZapFast fica em Rust.** Passar para Blood ou Odin
exige muito trabalho para quase nenhum ganho hoje. O experimento está encerrado.
Nada em `src/` foi alterado, e o produto não depende de nada desta pasta.

## Por quê

| Para seguir adiante | Precisa | Blood 0.0.19 | Odin `dev-2026-12` |
|---|---|---|---|
| Ganhos nos 13 casos representativos | 8 | 4 a 5 | 2 |
| Perdas | 0 | 2 a 3 | 10 |
| Memória, 100 mil conversas ÷ Rust | até 1,2 | 0,65 a 0,66 | 1,11 a 1,12 |
| Janela com 20 mil conversas (Rust: 131 MB) | | 286 MB | 114 MB |
| Interface que o ZapFast já tem | manter | não testada por inteiro | perde emoji, árabe, hindi, chinês, seleção de texto e leitor de tela |
| Linux, Windows e macOS | os três | sem versão para Windows | janela aberta só no Linux |

Os critérios foram fixados antes dos resultados. O veredito foi o mesmo em sete
execuções no CI, em três tipos de máquina. Não foi repetido em um PC.

E o trabalho não diminuiria: protocolo, arquivo cifrado, keyring, mídia e chamadas
continuariam em Rust. Só a interface seria reescrita, e passaria a pagar uma ponte
que hoje não existe.

## O que o experimento ensinou já está no ZapFast?

Conferido em `src/` nesta data. Não há nada a mudar por causa dele.

| Lição | No ZapFast |
|---|---|
| O custo está em serializar entre a interface e o backend: 66 µs sem JSON, 878 µs com ele, para 1000 conversas. | **Já está.** `Backend` (`src/backend.rs`) troca `Command` e `Event` tipados por canais entre threads, sem JSON. |
| Odin só ganhou no histórico, por fazer mais rápido uma busca linear pelo id. Um índice elimina a busca. | **Já está.** `Conversation::merge` (`src/app.rs`) monta um `HashMap` por id, e as páginas têm 60 mensagens. |
| Blood ganhou ao decodificar porque o Serde copia enums com `tag` interno antes de lê-los. | **Existe, sem peso.** `Content` (`src/model.rs`) usa `tag`, e o arquivo guarda cada mensagem assim. Nos testes o atributo custou perto de 0,4 µs por mensagem; em uma página de 60, seriam uns 25 µs. É uma estimativa, não foi medido no ZapFast. |
| Consultar em intervalos gasta CPU em repouso. | **Já está.** O backend acorda a janela pelo `Waker`. |

## O que foi feito

1. **Auditoria e primeira PoC** ([PR #1](https://github.com/omurilomota/zapfast/pull/1)).
   Leitura do ZapFast e do Blood e uma janela que nunca tinha sido compilada.
2. **Blood de verdade** ([PR #2](https://github.com/omurilomota/zapfast/pull/2)).
   A PoC original falhava ao carregar. Foi refeita, com janela, testes, uma C ABI
   em Rust e medições.
3. **Backend real.** A mesma janela sobre o `Backend` do ZapFast, com arquivo
   cifrado, conta inventada e sem rede. Conversas trancadas ou removidas
   deixam de ficar na memória, e cada resposta é ligada ao seu comando.
4. **Rust × Blood × Odin.** A mesma janela e os mesmos 28 casos nas três
   linguagens, com resultados idênticos conferidos por soma de verificação.

Resultado: viável tecnicamente, sem vantagem que pague a reescrita. 0% do ZapFast
foi migrado.

## Onde está cada coisa

| Documento | Conteúdo |
|---|---|
| [odin-migration/README.md](odin-migration/README.md) | A comparação: medidas, Odin por dentro, limites, como rodar |
| [odin-migration/SPEC.md](odin-migration/SPEC.md) | Casos, dados e critérios |
| [blood-migration/README.md](blood-migration/README.md) | A PoC em Blood, a arquitetura e os limites do Blood |
| [blood-migration/BASELINE.md](blood-migration/BASELINE.md) | Ambiente e medições do ZapFast e da PoC |
| [blood-migration/AUDIT.md](blood-migration/AUDIT.md) | Auditoria dos dois projetos |
| [blood-migration/COMPATIBILITY.md](blood-migration/COMPATIBILITY.md) | O que cada parte do ZapFast exigiria |
| [blood-migration/bridge/CONTRACT.md](blood-migration/bridge/CONTRACT.md) | Contrato da C ABI |

O [workflow](../.github/workflows/blood-migration.yml) só roda em pull requests que
mexem aqui, ou à mão. Os commits citados nos documentos estão no PR #2, que entrou
na `main` como um só.

## Quando reabrir

Só se algo mudar de fato: Blood com versão estável, Windows e janela Linux sem o
contorno do [#229](https://github.com/anomalyco/blood/issues/229); ou, em Odin, uma
interface com composição de texto e acessibilidade. Nesse caso, rode
`odin-migration/scripts/run.sh` com as versões novas e os mesmos critérios.
