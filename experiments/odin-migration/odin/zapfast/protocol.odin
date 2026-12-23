// The JSON messages exchanged with the Rust worker, version 1. The Rust side is
// `blood-migration/bridge/rust/src/protocol.rs`.
package zapfast

import "base:runtime"
import "core:encoding/json"

VERSION :: 1

Refresh :: struct {}
Select_Chat :: struct {
	chat: string,
}
Send_Text :: struct {
	chat:      string,
	text:      string,
	client_id: string,
}
Command :: union {
	Refresh,
	Select_Chat,
	Send_Text,
}

Error_Code :: enum {
	unknown_chat,
	read_only_chat,
	empty_text,
	text_too_long,
	event_too_large,
	unavailable,
	unconfirmed,
	worker_failed,
}

Ready :: struct {}
Stopped :: struct {}
Snapshot :: struct {
	chats: [dynamic]Chat,
}
Chat_Updated :: struct {
	chat: Chat,
}
Messages :: struct {
	chat:     string,
	messages: [dynamic]Message,
}
Message_Updated :: struct {
	client_id: Maybe(string),
	message:   Message,
}
Message_Deleted :: struct {
	chat: string,
	id:   string,
}
Failed :: struct {
	code: Error_Code,
}
Event :: union {
	Ready,
	Snapshot,
	Chat_Updated,
	Messages,
	Message_Updated,
	Message_Deleted,
	Failed,
	Stopped,
}

// Owns the strings of its event, unless `apply` takes them over.
Event_Envelope :: struct {
	command_id: Maybe(u64),
	event:      Event,
}

Decode_Error :: enum {
	None,
	Malformed,
	Other_Version,
}

ENCODING :: json.Marshal_Options {
	spec           = .JSON,
	use_enum_names = true,
}

// The caller deletes the bytes.
encode_command :: proc(id: u64, command: Command) -> []byte {
	// `core:encoding/json` writes a union as its variant, without a tag.
	Tag :: struct {
		type: string,
	}
	Tagged_Chat :: struct {
		type, chat: string,
	}
	Tagged_Text :: struct {
		type, chat, text, client_id: string,
	}
	switch c in command {
	case Refresh:
		return envelope(id, Tag{"refresh"})
	case Select_Chat:
		return envelope(id, Tagged_Chat{"select_chat", c.chat})
	case Send_Text:
		return envelope(id, Tagged_Text{"send_text", c.chat, c.text, c.client_id})
	}
	return nil
}

@(private)
envelope :: proc(id: u64, command: $T) -> []byte {
	Envelope :: struct {
		v:       u32,
		id:      u64,
		command: T,
	}
	// Strings and integers only: this cannot fail, and the worker refuses an
	// empty command as malformed.
	bytes, _ := json.marshal(Envelope{VERSION, id, command}, ENCODING)
	return bytes
}

// Reads the version and the event's type first, then the event itself. A field
// that is missing reads as its zero value: unlike serde, `core:encoding/json`
// has no required fields.
decode_event :: proc(data: []byte) -> (envelope: Event_Envelope, err: Decode_Error) {
	Head :: struct {
		v:          Maybe(u32),
		command_id: Maybe(u64),
		event:      struct {
			type: string,
		},
	}
	head: Head
	runtime.DEFAULT_TEMP_ALLOCATOR_TEMP_GUARD()
	bad := json.unmarshal(data, &head, .JSON, context.temp_allocator, {.Skip_Validation})
	version, numbered := head.v.?
	if numbered && version != VERSION {return {}, .Other_Version}
	if bad != nil || !numbered {return {}, .Malformed}
	envelope.command_id = head.command_id
	ok := true
	switch head.event.type {
	case "ready":
		envelope.event = Ready{}
	case "snapshot":
		envelope.event, ok = body(data, Snapshot)
	case "chat_updated":
		envelope.event, ok = body(data, Chat_Updated)
	case "messages":
		envelope.event, ok = body(data, Messages)
	case "message_updated":
		envelope.event, ok = body(data, Message_Updated)
	case "message_deleted":
		envelope.event, ok = body(data, Message_Deleted)
	case "error":
		envelope.event, ok = body(data, Failed)
	case "stopped":
		envelope.event = Stopped{}
	case:
		ok = false
	}
	if !ok {
		destroy_event(envelope.event)
		return {}, .Malformed
	}
	return
}

// The first pass checked the syntax, so this one skips that.
@(private)
body :: proc(data: []byte, $T: typeid) -> (T, bool) {
	Body :: struct {
		event: T,
	}
	b: Body
	err := json.unmarshal(data, &b, .JSON, flags = {.Skip_Validation, .Disallow_Integer_Wrap})
	// This error owns the name of the field it is about.
	if e, ok := err.(json.Unsupported_Type_Error); ok {delete(e.field)}
	return b.event, err == nil
}

destroy_event :: proc(event: Event) {
	switch e in event {
	case Snapshot:
		for c in e.chats {destroy_chat(c)}
		delete(e.chats)
	case Chat_Updated:
		destroy_chat(e.chat)
	case Messages:
		delete(e.chat)
		for m in e.messages {destroy_message(m)}
		delete(e.messages)
	case Message_Updated:
		delete(e.client_id.? or_else "")
		destroy_message(e.message)
	case Message_Deleted:
		delete(e.chat)
		delete(e.id)
	case Ready, Failed, Stopped:
	}
}
