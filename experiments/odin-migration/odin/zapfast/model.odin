// Chats and messages held in memory, and the rules that keep them ordered: the
// same ones as `zapfast_poc/src/model.blood`.
//
// Every string in a Store belongs to it and was allocated with
// `context.allocator`. A procedure that takes a Chat or a Message by value
// takes over its strings.
package zapfast

import "base:runtime"
import "core:slice"
import "core:strings"

// The names are the JSON the bridge carries, hence the lower case.
Chat_Kind :: enum {
	direct,
	group,
	channel,
}

Delivery :: enum {
	sending,
	sent,
	delivered,
	read,
	failed,
}

Chat_Filter :: enum {
	All,
	Unread,
	Groups,
	Favorites,
}

Chat :: struct {
	id:            string,
	name:          string,
	kind:          Chat_Kind,
	last_activity: i64, // Unix seconds of the newest message.
	unread:        u32,
	favorite:      bool,
	preview:       string,
}

Message :: struct {
	id:        string,
	chat:      string,
	from_me:   bool,
	sender:    string,
	text:      string,
	timestamp: i64,
	delivery:  Delivery,
}

Store :: struct {
	chats:    [dynamic]Chat,
	messages: [dynamic]Message,
}

// Why a message was not accepted. Nothing changes in the store.
Send_Error :: enum {
	None,
	Unknown_Chat,
	Read_Only_Chat,
	Empty_Text,
}

destroy_chat :: proc(c: Chat) {
	delete(c.id)
	delete(c.name)
	delete(c.preview)
}

destroy_message :: proc(m: Message) {
	delete(m.id)
	delete(m.chat)
	delete(m.sender)
	delete(m.text)
}

destroy_store :: proc(s: ^Store) {
	for c in s.chats {destroy_chat(c)}
	for m in s.messages {destroy_message(m)}
	delete(s.chats)
	delete(s.messages)
	s^ = {}
}

matches_filter :: proc(c: Chat, filter: Chat_Filter) -> bool {
	switch filter {
	case .All:
		return true
	case .Unread:
		return c.unread > 0
	case .Groups:
		return c.kind == .group
	case .Favorites:
		return c.favorite
	}
	return true
}

// Whether the chat's name or preview contains `query`, ignoring case. A blank
// query matches everything.
matches_query :: proc(c: Chat, query: string) -> bool {
	runtime.DEFAULT_TEMP_ALLOCATOR_TEMP_GUARD()
	needle := strings.to_lower(strings.trim_space(query), context.temp_allocator)
	return(
		needle == "" ||
		strings.contains(strings.to_lower(c.name, context.temp_allocator), needle) ||
		strings.contains(strings.to_lower(c.preview, context.temp_allocator), needle) \
	)
}

// Rows of `s.chats` to list: those passing both the filter and the search,
// newest activity first. Chats with equal activity keep their stored order.
// The caller deletes the rows.
visible_chats :: proc(s: ^Store, filter: Chat_Filter, query: string) -> []int {
	rows: [dynamic]int
	for c, ix in s.chats {
		if matches_filter(c, filter) && matches_query(c, query) {append(&rows, ix)}
	}
	// Odin has no closures: `context` carries the store to the comparison.
	context.user_ptr = s
	slice.stable_sort_by(rows[:], proc(a, b: int) -> bool {
		s := (^Store)(context.user_ptr)
		return s.chats[a].last_activity > s.chats[b].last_activity
	})
	return rows[:]
}

// Rows of `s.messages` in one chat, oldest first. Messages with an equal
// timestamp keep the order they arrived in. The caller deletes the rows.
messages_in :: proc(s: ^Store, chat: string) -> []int {
	rows: [dynamic]int
	for m, ix in s.messages {
		if m.chat == chat {append(&rows, ix)}
	}
	context.user_ptr = s
	slice.stable_sort_by(rows[:], proc(a, b: int) -> bool {
		s := (^Store)(context.user_ptr)
		return s.messages[a].timestamp < s.messages[b].timestamp
	})
	return rows[:]
}

find_chat :: proc(s: ^Store, id: string) -> (ix: int, found: bool) {
	for &c, at in s.chats {
		if c.id == id {return at, true}
	}
	return
}

find_message :: proc(s: ^Store, id: string) -> (ix: int, found: bool) {
	for &m, at in s.messages {
		if m.id == id {return at, true}
	}
	return
}

total_unread :: proc(s: ^Store) -> (total: int) {
	for c in s.chats {total += int(c.unread)}
	return
}

mark_read :: proc(s: ^Store, chat: string) {
	if ix, ok := find_chat(s, chat); ok {s.chats[ix].unread = 0}
}

// Appends an outgoing message as `sending` under `id`, and moves its chat to
// the top by giving it the newest activity of all. Copies what it keeps.
send_text :: proc(s: ^Store, chat, text, id: string) -> Send_Error {
	ix, ok := find_chat(s, chat)
	if !ok {return .Unknown_Chat}
	if s.chats[ix].kind == .channel {return .Read_Only_Chat}
	if strings.trim_space(text) == "" {return .Empty_Text}
	newest := s.chats[ix].last_activity
	for c in s.chats {newest = max(newest, c.last_activity)}
	append(
		&s.messages,
		Message {
			id = strings.clone(id),
			chat = strings.clone(chat),
			from_me = true,
			sender = strings.clone("You"),
			text = strings.clone(text),
			timestamp = newest + 1,
			delivery = .sending,
		},
	)
	s.chats[ix].last_activity = newest + 1
	replace(&s.chats[ix].preview, text)
	return .None
}

// Stores a message, replacing the one that has its id or, for the first answer
// to a send, the local one under `client_id`. Delivery never goes backwards, so
// late or repeated updates are harmless. A message of a chat that is not listed
// is dropped: that chat was removed or locked.
put_message :: proc(s: ^Store, client_id: Maybe(string), message: Message) {
	message := message
	at, listed := find_chat(s, message.chat)
	if !listed {
		destroy_message(message)
		return
	}
	if message.timestamp >= s.chats[at].last_activity {
		s.chats[at].last_activity = message.timestamp
		replace(&s.chats[at].preview, message.text)
	}
	ix, found := find_message(s, message.id)
	if !found {
		if local, ok := client_id.?; ok {ix, found = find_message(s, local)}
	}
	if !found {
		append(&s.messages, message)
		return
	}
	before := s.messages[ix]
	if rank(before.delivery) > rank(message.delivery) {message.delivery = before.delivery}
	destroy_message(before)
	s.messages[ix] = message
}

// `failed` ranks lowest: a later confirmation from the phone overrules it.
@(private)
rank :: proc(d: Delivery) -> int {
	switch d {
	case .failed:
		return 0
	case .sending:
		return 1
	case .sent:
		return 2
	case .delivered:
		return 3
	case .read:
		return 4
	}
	return 0
}

mark_failed :: proc(s: ^Store, id: string) {
	if ix, ok := find_message(s, id); ok && s.messages[ix].delivery == .sending {
		s.messages[ix].delivery = .failed
	}
}

// Replaces the whole list. It is the authority on what may be kept, so the
// messages of every chat it leaves out go too.
put_snapshot :: proc(s: ^Store, chats: [dynamic]Chat) {
	for c in s.chats {destroy_chat(c)}
	delete(s.chats)
	s.chats = chats
	kept := 0
	for m in s.messages {
		if _, ok := find_chat(s, m.chat); ok {
			s.messages[kept] = m
			kept += 1
		} else {
			destroy_message(m)
		}
	}
	resize(&s.messages, kept)
}

remove_message :: proc(s: ^Store, chat, id: string) {
	ix, ok := find_message(s, id)
	if !ok || s.messages[ix].chat != chat {return}
	destroy_message(s.messages[ix])
	ordered_remove(&s.messages, ix)
}

put_chat :: proc(s: ^Store, chat: Chat) {
	if ix, ok := find_chat(s, chat.id); ok {
		destroy_chat(s.chats[ix])
		s.chats[ix] = chat
	} else {
		append(&s.chats, chat)
	}
}

// Replaces one chat's history, keeping local messages still on their way.
// Takes over the messages; `chat` is only read.
put_history :: proc(s: ^Store, chat: string, messages: [dynamic]Message) {
	kept := 0
	for m in s.messages {
		if m.chat != chat || m.delivery == .sending || m.delivery == .failed {
			s.messages[kept] = m
			kept += 1
		} else {
			destroy_message(m)
		}
	}
	resize(&s.messages, kept)
	for m in messages {put_message(s, nil, m)}
	delete(messages)
}

@(private)
replace :: proc(owned: ^string, text: string) {
	old := owned^
	owned^ = strings.clone(text)
	delete(old)
}
