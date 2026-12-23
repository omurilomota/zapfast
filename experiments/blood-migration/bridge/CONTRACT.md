# Contrato da bridge, versão 1

Interna a um processo: não é API para outros programas. Assinaturas, códigos,
limites e regras de posse estão em [`zapfast_bridge.h`](zapfast_bridge.h); um
teste compara suas constantes com o código. Aqui ficam as mensagens e o ciclo de vida.

## Mensagens

JSON UTF-8 com `v: 1`. Outra versão é recusada com `ZFB_ERR_PROTOCOL`. Campos
desconhecidos são ignorados em comandos e eventos, e recusados na configuração.

```jsonc
// comando: o chamador escolhe o id
{"v":1, "id":7, "command":{"type":"refresh"}}
{"type":"select_chat", "chat":"…"}
{"type":"send_text", "chat":"…", "text":"…", "client_id":"local-7"}

// evento: command_id é nulo quando ninguém o pediu
{"v":1, "command_id":7, "event":{"type":"snapshot", "chats":[…]}}
```

| Evento | Significado |
|---|---|
| `ready` | O backend aceita comandos. |
| `snapshot {chats}` | A lista inteira; substitui a anterior. |
| `chat_updated {chat}` | Uma conversa nova ou mudada. |
| `messages {chat, messages}` | O histórico da conversa; substitui o anterior. |
| `message_updated {client_id, message}` | Uma mensagem. `client_id` liga a primeira à linha provisória da UI. |
| `error {code}` | `unknown_chat`, `read_only_chat`, `empty_text`, `text_too_long`, `event_too_large`, `unavailable`, `worker_failed`. Nunca leva texto do backend. |
| `stopped` | O worker terminou; não há mais eventos. |

`Chat`: `id, name, kind (direct|group|channel), last_activity, unread, favorite,
preview`. `Message`: `id, chat, from_me, sender, text, timestamp, delivery
(sending|sent|delivered|read|failed)`. Todos obrigatórios; datas em segundos.

## Ciclo de vida

`create` → `send_command` / `poll_event` → `shutdown` → `poll_event` até
`ZFB_ERR_CLOSED` → `destroy`. `shutdown` é opcional: `destroy` faz o mesmo e é a
única chamada que espera.

- Um handle por conta. Handles não compartilham estado e não são reutilizados;
  um handle velho dá erro, nunca acesso inválido.
- Filas limitadas: comandos demais dão `ZFB_ERR_BUSY`; eventos demais seguram o
  worker até alguém ler, mas nunca o encerramento.
- Um panic no worker vira `error {worker_failed}`; um panic numa chamada,
  `ZFB_ERR_PANIC`. Exige `panic = "unwind"`: o perfil de release do ZapFast usa
  `abort`, então ligar isto ao produto pediria outro perfil.

## O que o adaptador do backend real não leva

Mídia, reações, citações, enquetes, presença, digitação, exclusões, limpeza de
conversa, várias páginas de histórico, chamadas e pareamento. `Disconnected` não
tem evento: o envio é recusado com `unavailable` quando o backend o recusa.
