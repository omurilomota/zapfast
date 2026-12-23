// The window's state and how it changes. The interface never waits for the
// backend: an action changes local state and leaves a command in `outbox`, and
// whoever runs the loop sends it and feeds the answers to `apply`.
package zapfast

import "core:fmt"

// What stands behind the window.
Link :: enum {
	Connecting,
	Ready,
	Closed,
}

// A command waiting to be sent, encoded, under the id its answers will carry.
Outgoing :: struct {
	id:   u64,
	json: []byte,
}

// microui edits text in place, in a buffer of a fixed size.
Field :: struct($N: int) {
	bytes: [N]u8,
	len:   int,
}

State :: struct {
	store:    Store,
	filter:   Chat_Filter,
	query:    Field(256),
	draft:    Field(4096),
	selected: string, // Empty when no chat is open.
	link:     Link,
	notice:   string, // Always a constant.
	outbox:   [dynamic]Outgoing,
	last_id:  u64, // Ids double as local message ids.
	answered: u64, // The newest command the backend answered.
	quit:     bool,
	follow:   int, // Frames left in which the history scrolls to its end.
}

destroy_state :: proc(s: ^State) {
	destroy_store(&s.store)
	delete(s.selected)
	for out in s.outbox {delete(out.json)}
	delete(s.outbox)
	s^ = {}
}

text_of :: proc(f: ^Field($N)) -> string {return string(f.bytes[:f.len])}

set_text :: proc(f: ^Field($N), text: string) {f.len = copy(f.bytes[:], text)}

// Whether the backend owes an answer, so it is worth polling often.
is_waiting :: proc(s: ^State) -> bool {
	return s.link == .Connecting || s.answered < s.last_id
}

local_id :: proc(id: u64) -> string {return fmt.tprintf("local-%d", id)}

@(private)
queue :: proc(s: ^State, command: Command) {
	s.last_id += 1
	append(&s.outbox, Outgoing{s.last_id, encode_command(s.last_id, command)})
}

select_chat :: proc(s: ^State, id: string) {
	if _, ok := find_chat(&s.store, id); !ok {return}
	mark_read(&s.store, id)
	replace(&s.selected, id)
	queue(s, Select_Chat{s.selected})
	s.follow = FOLLOW
}

@(private)
FOLLOW :: 3

send_draft :: proc(s: ^State) {
	if s.link != .Ready {
		s.notice = "Not connected. The draft was kept."
		return
	}
	if s.selected == "" {return}
	local := local_id(s.last_id + 1)
	switch send_text(&s.store, s.selected, text_of(&s.draft), local) {
	case .None:
		queue(s, Send_Text{s.selected, text_of(&s.draft), local})
		s.draft.len = 0
		s.notice = ""
		s.follow = FOLLOW
	case .Unknown_Chat:
		s.notice = "This chat no longer exists."
	case .Read_Only_Chat:
		s.notice = "Only its owner can post in this channel."
	case .Empty_Text:
	}
}

// Folds one backend event into the state, which takes over what it owns.
apply :: proc(s: ^State, envelope: Event_Envelope) {
	id, answers := envelope.command_id.?
	if answers {s.answered = max(s.answered, id)}
	switch e in envelope.event {
	case Ready:
		s.link = .Ready
	case Snapshot:
		put_snapshot(&s.store, e.chats)
		if _, ok := find_chat(&s.store, s.selected); !ok && s.selected != "" {
			replace(&s.selected, "")
			// Written for a chat that may no longer be seen.
			s.draft.len = 0
		}
	case Chat_Updated:
		put_chat(&s.store, e.chat)
	case Messages:
		put_history(&s.store, e.chat, e.messages)
		delete(e.chat)
		s.follow = FOLLOW
	case Message_Updated:
		put_message(&s.store, e.client_id, e.message)
		delete(e.client_id.? or_else "")
	case Message_Deleted:
		remove_message(&s.store, e.chat, e.id)
		delete(e.chat)
		delete(e.id)
	case Failed:
		// An unconfirmed message may have gone out, so it is not "Not sent".
		if e.code != .unconfirmed && answers {mark_failed(&s.store, local_id(id))}
		if e.code == .worker_failed {s.link = .Closed}
		s.notice = error_text(e.code)
	case Stopped:
		s.link = .Closed
	}
}

// Marks a command that never reached the backend. `reason` is a constant.
undelivered :: proc(s: ^State, id: u64, reason: string) {
	s.answered = id
	mark_failed(&s.store, local_id(id))
	s.notice = reason
}

@(private)
error_text :: proc(code: Error_Code) -> string {
	switch code {
	case .unknown_chat:
		return "This chat no longer exists."
	case .read_only_chat:
		return "Only its owner can post in this channel."
	case .empty_text:
		return "The message was empty."
	case .text_too_long:
		return "The message is too long."
	case .event_too_large:
		return "The backend's answer was too large."
	case .unavailable:
		return "Not available while offline."
	case .unconfirmed:
		return "The backend did not confirm the message. It may have been sent."
	case .worker_failed:
		return "The backend stopped unexpectedly."
	}
	return ""
}

@(private)
delivery_text :: proc(d: Delivery) -> string {
	switch d {
	case .sending:
		return "Sending"
	case .sent:
		return "Sent"
	case .delivered:
		return "Delivered"
	case .read:
		return "Read"
	case .failed:
		return "Not sent"
	}
	return ""
}
