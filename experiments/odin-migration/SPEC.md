# Comparação Rust × Blood × Odin: especificação e critérios

Escrito **antes** de qualquer medição e enviado ao GitHub depois de um primeiro
teste local só do Odin, sem comparação. Os critérios não mudaram desde então. As
três implementações fazem o mesmo trabalho sobre os mesmos dados e têm de chegar
ao mesmo resultado: cada caso devolve uma soma de verificação, e
`scripts/compare.py` recusa a comparação quando as três não são iguais.

## Regras

- Mesmo algoritmo nas três, escrito com a biblioteca padrão de cada linguagem.
  Nenhuma recebe uma versão afinada só para ela.
- Verificação de limites ligada nas três. Rust com o perfil de release do
  ZapFast (`lto = "thin"`, `codegen-units = 1`), exceto `panic = "unwind"`, que
  a ponte exige. Odin com `-o:speed`. Blood com o build padrão, que é o de release.
- 3 rodadas de aquecimento e 15 medidas por caso. O corredor repete tudo em 3
  passagens, alternando a ordem das linguagens, na mesma máquina.
- Preparar os dados e calcular a soma fica fora do tempo medido. Liberar a
  memória que a própria operação descarta fica dentro.
- O CI valida que os resultados são iguais. Os tempos dele são indicativos: as
  máquinas são compartilhadas.

## Dados

`i` começa em 0 e a divisão é inteira.

| Campo da conversa | Valor |
|---|---|
| `id` | `chat-{i}` |
| `name` | `{NOMES[i % 8]} {SOBRENOMES[(i / 8) % 8]} {i}` |
| `kind` | `group` se `i % 4 == 0`, senão `direct` |
| `last_activity` | `1700000000 + ((i * 7919) % n) / 2`, com empates |
| `unread` | `i % 3` |
| `favorite` | `i % 7 == 0` |
| `preview` | `{TEXTOS[i % 8]} #{i}` |

| Campo da mensagem | Valor |
|---|---|
| `id` | `{prefixo}-{i}` |
| `chat` | `chat-{i % conversas}` |
| `from_me` | `i % 2 == 1` |
| `sender` | `You` se `from_me`, senão `NOMES[i % 8]` |
| `text` | `{TEXTOS[(i / 2) % 8]} Mensagem {i}` |
| `timestamp` | `1700000000 + i` |
| `delivery` | dado pelo caso |

- NOMES: Ana, Bruno, Célia, Davi, Érica, Flávio, Graça, Hugo.
- SOBRENOMES: Almeida, Barros, Conceição, Duarte, Esteves, Farias, Gonçalves, Íris.
- TEXTOS: `Bom dia! Tudo certo para hoje?`, `Vou passar no mercado e comprar CAFÉ.`,
  `Reunião às 10h, sala 3`, `Obrigado pela ajuda ontem`, `Te ligo depois do almoço`,
  `O café está pronto`, `Fotos da viagem à praia`, `Relatório enviado, confira por favor`.

## A. Lógica

| Caso | Operação medida |
|---|---|
| `filter_sort_{5,1000,10000,100000}` | conversas não lidas, da atividade mais recente para a mais antiga; empates mantêm a ordem guardada |
| `search_{1000,10000,100000}` | conversas cujo nome ou prévia contém `CAFÉ`, sem diferenciar maiúsculas, na mesma ordem |
| `insert_{1,100,10000}` | `put_message` de mensagens novas (`msg-1000` em diante, `sent`) em 100 conversas e 1000 mensagens |
| `update_{1,100,10000}` | `put_message` de `msg-0` em diante, com ` (editada)` no texto e `read`, em 100 conversas e `max(1000, n)` mensagens `sent` |
| `history_{100,1000,10000}` | `put_history` de `chat-0` com as mesmas `hist-*`, agora `read`, sobre 1000 mensagens de 100 conversas e as `hist-*` como `sent` |
| `json_encode_command` | comando `send_text` com acento e aspas |
| `json_decode_message` | evento `message_updated`, como o app o lê: versão primeiro, envelope depois |
| `json_{encode,decode}_chats_1000` | evento `snapshot` |
| `json_{encode,decode}_messages_10000` | evento `messages`, uma conversa |

A busca de mensagem por id é linear, como na PoC em Blood, que está congelada.
`insert_10000`, `update_10000` e `history_10000` medem por isso um custo
quadrático, igual nas três.

## B. Ponte

| Caso | O que mede |
|---|---|
| `null_call` | `zfb_abi_version` |
| `rt_{5,1000}` | `refresh` até o `snapshot` decodificado, com 5 e 1000 conversas |
| `rt_*_send`, `_wait`, `_copy`, `_decode` | a mesma volta em partes: codificar e enviar; esperar o worker em Rust; copiar e liberar o buffer; decodificar |
| `flood` | enviar sem ler até a fila recusar por 100 ms, depois ler tudo; nenhuma resposta pode faltar nem mudar de ordem |
| `burst_1000` | 1000 envios de texto até a última confirmação, aplicando todos os eventos ao estado |

`rt_*` publica P50, P95 e P99 das voltas individuais: 500 por rodada com 5
conversas, 30 com 1000.

## C. Interface

`frame_1000`: um quadro sem janela, 980 × 620, 1000 conversas e uma conversa
aberta com 20 mensagens. Compara **pilhas completas**, não linguagens: Blood usa
`pkg/ui`, Odin usa microui e Rust usa egui, o toolkit do ZapFast. Nenhum dos três
inclui a GPU. Blood e Odin usam métricas de texto simplificadas; egui usa fontes
reais. Por isso este caso não pesa na contagem abaixo.

Na janela: início, memória proporcional (PSS), CPU e despertares em repouso, e
tamanho do binário.

## D. Critérios de decisão

**Casos representativos**, os que correspondem a uma ação de quem usa o app:
`filter_sort_1000`, `filter_sort_10000`, `search_1000`, `search_10000`,
`insert_1`, `insert_100`, `update_1`, `history_100`, `history_1000`,
`json_decode_message`, `json_decode_chats_1000`, `rt_5` e `rt_1000`.

1. Um caso é **ganho** quando a mediana fica pelo menos 20% abaixo da de Rust e
   a pior passagem ainda ganha da melhor de Rust. **Perda** é o inverso.
2. O ganho é **relevante** quando também poupa ao menos 1 ms por ação. Este
   limite é um acréscimo meu: abaixo dele a diferença é real, mas ninguém a
   percebe em um quadro de 16,7 ms.
3. A linguagem é **candidata** quando ganha em pelo menos 60% dos casos
   representativos, não perde em nenhum, algum ganho é relevante e a memória com
   100 mil conversas fica em até 1,2 vez a de Rust.
4. Mesmo candidata, precisa manter o que a interface do ZapFast já faz e rodar
   em Linux, Windows e macOS.

| Resultado | Decisão |
|---|---|
| Odin é candidata e passa no item 4 | investigar a migração de componentes |
| Blood ganha em alguns casos, mas perde em memória ou portabilidade | manter como experimento |
| Rust continua competitiva e melhor integrada | continuar em Rust |
| Ninguém é candidata | encerrar a tentativa de migração |
