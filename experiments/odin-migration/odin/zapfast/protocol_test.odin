package zapfast

import "core:strings"
import "core:testing"

@(private = "file")
decode :: proc(text: string) -> (Event_Envelope, Decode_Error) {
	return decode_event(transmute([]byte)text)
}

@(test)
commands_have_the_documented_wire_form :: proc(t: ^testing.T) {
	text := encode_command(7, Send_Text{"a", `say "hi"`, "c1"})
	defer delete(text)
	testing.expect_value(t, string(text), `{"v":1,"id":7,"command":{"type":"send_text","chat":"a","text":"say \"hi\"","client_id":"c1"}}`)
	refresh := encode_command(8, Refresh{})
	defer delete(refresh)
	testing.expect_value(t, string(refresh), `{"v":1,"id":8,"command":{"type":"refresh"}}`)
	chat := encode_command(9, Select_Chat{"olá\n"})
	defer delete(chat)
	testing.expect_value(t, string(chat), `{"v":1,"id":9,"command":{"type":"select_chat","chat":"olá\n"}}`)
}

@(test)
events_decode_from_the_documented_wire_form :: proc(t: ^testing.T) {
	e, err := decode(`{"v":1,"command_id":2,"event":{"type":"message_updated","client_id":"c","message":{"id":"m","chat":"a","from_me":true,"sender":"You","text":"ol\u00e1","timestamp":5,"delivery":"delivered"}}}`)
	defer destroy_event(e.event)
	testing.expect_value(t, err, Decode_Error.None)
	testing.expect_value(t, e.command_id, 2)
	updated, ok := e.event.(Message_Updated)
	testing.expect(t, ok)
	testing.expect_value(t, updated.client_id, "c")
	testing.expect_value(t, updated.message.text, "olá")
	testing.expect_value(t, updated.message.delivery, Delivery.delivered)

	failed, failed_err := decode(`{"v":1,"command_id":null,"event":{"type":"error","code":"read_only_chat"}}`)
	testing.expect_value(t, failed_err, Decode_Error.None)
	testing.expect_value(t, failed.command_id, nil)
	testing.expect_value(t, failed.event.(Failed).code, Error_Code.read_only_chat)
}

@(test)
every_event_is_decoded :: proc(t: ^testing.T) {
	texts := [?]string {
		`{"type":"ready"}`,
		`{"type":"snapshot","chats":[{"id":"a","name":"A","kind":"group","last_activity":-5,"unread":3,"favorite":true,"preview":""}]}`,
		`{"type":"chat_updated","chat":{"id":"a","name":"A","kind":"channel","last_activity":1,"unread":0,"favorite":false,"preview":"p"}}`,
		`{"type":"messages","chat":"a","messages":[]}`,
		`{"type":"message_updated","client_id":null,"message":{"id":"m","chat":"a","from_me":false,"sender":"","text":"","timestamp":1,"delivery":"read"}}`,
		`{"type":"message_deleted","chat":"a","id":"m"}`,
		`{"type":"stopped"}`,
	}
	for text in texts {
		whole := [?]string{`{"v":1,"command_id":null,"event":`, text, `}`}
		joined := join(whole[:])
		e, err := decode(joined)
		testing.expectf(t, err == .None, "%s", text)
		if s, ok := e.event.(Snapshot); ok {
			testing.expect_value(t, len(s.chats), 1)
			testing.expect_value(t, s.chats[0].kind, Chat_Kind.group)
			testing.expect_value(t, s.chats[0].last_activity, -5)
		}
		destroy_event(e.event)
	}
}

// Also proves that a half-read event leaves nothing behind: the test runner
// reports leaks.
@(test)
malformed_events_and_other_versions_are_told_apart :: proc(t: ^testing.T) {
	bad := [?]string {
		"",
		"{",
		"[]",
		`{"v":1}`,
		`{"v":1,"command_id":null,"event":{"type":"surprise"}}`,
		`{"v":1,"command_id":null,"event":{"type":"error","code":"surprise"}}`,
		`{"v":1,"command_id":null,"event":{"type":"message_deleted","chat":"a","id":5}}`,
		`{"v":1,"command_id":null,"event":{"type":"snapshot","chats":[{"id":"a","name":"A","kind":"surprise"}]}}`,
		`{"v":1,"command_id":null,"event":{"type":"snapshot","chats":[{"id":"a","unread":-1}]}}`,
		`{"v":1,"command_id":null,"event":{"type":"messages","chat":"a","messages":[{"id":"m"}`,
	}
	for text in bad {
		e, err := decode(text)
		testing.expectf(t, err == .Malformed, "%s gave %v %v", text, err, e)
	}
	_, err := decode(`{"v":2,"anything":[]}`)
	testing.expect_value(t, err, Decode_Error.Other_Version)
}

@(private = "file")
join :: proc(parts: []string) -> string {
	return strings.concatenate(parts, context.temp_allocator)
}
