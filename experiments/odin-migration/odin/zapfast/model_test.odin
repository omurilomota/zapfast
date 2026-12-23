package zapfast

import "core:fmt"
import "core:strings"
import "core:testing"

@(private = "file")
chat :: proc(id, name: string, activity: i64, unread: u32 = 0, kind := Chat_Kind.direct, favorite := false, preview := "") -> Chat {
	return {strings.clone(id), strings.clone(name), kind, activity, unread, favorite, strings.clone(preview)}
}

@(private = "file")
message :: proc(id, chat: string, timestamp: i64, text := "", delivery := Delivery.sent) -> Message {
	return {strings.clone(id), strings.clone(chat), false, strings.clone(""), strings.clone(text), timestamp, delivery}
}

@(private = "file")
chats_of :: proc(activity: ..i64) -> (s: Store) {
	for at, ix in activity {append(&s.chats, chat(fmt.tprintf("c%d", ix), fmt.tprintf("Chat %d", ix), at))}
	return
}

sample :: proc() -> (s: Store) {
	append(&s.chats, chat("bob", "Bob", 100))
	append(&s.chats, chat("alice", "Alice", 300, 2, favorite = true, preview = "Olá, até logo"))
	append(&s.chats, chat("news", "News", 50, kind = .channel))
	append(&s.chats, chat("team", "Team", 200, 5, .group))
	return
}

@(private = "file")
order :: proc(s: ^Store, filter: Chat_Filter, query := "") -> string {
	rows := visible_chats(s, filter, query)
	defer delete(rows)
	b := strings.builder_make(context.temp_allocator)
	for ix in rows {fmt.sbprintf(&b, "%s ", s.chats[ix].id)}
	return strings.to_string(b)
}

@(private = "file")
ids_in :: proc(s: ^Store, chat: string) -> string {
	rows := messages_in(s, chat)
	defer delete(rows)
	b := strings.builder_make(context.temp_allocator)
	for ix in rows {fmt.sbprintf(&b, "%s ", s.messages[ix].id)}
	return strings.to_string(b)
}

@(test)
chats_are_sorted_newest_first :: proc(t: ^testing.T) {
	s := chats_of(200, 500, 100, 400, 300)
	defer destroy_store(&s)
	testing.expect_value(t, order(&s, .All), "c1 c3 c4 c0 c2 ")
}

@(test)
equal_activity_keeps_the_stored_order :: proc(t: ^testing.T) {
	s := chats_of(7, 9, 7, 9, 7)
	defer destroy_store(&s)
	testing.expect_value(t, order(&s, .All), "c1 c3 c0 c2 c4 ")
	none: Store
	testing.expect_value(t, order(&none, .All), "")
}

@(test)
hundreds_of_chats_are_sorted :: proc(t: ^testing.T) {
	s: Store
	defer destroy_store(&s)
	for ix in 0 ..< 500 {append(&s.chats, chat("c", "Chat", i64(ix * 7919 % 500)))}
	rows := visible_chats(&s, .All, "")
	defer delete(rows)
	testing.expect_value(t, len(rows), 500)
	for ix, at in rows {testing.expect_value(t, s.chats[ix].last_activity, i64(499 - at))}
}

@(test)
filters_and_search_narrow_the_list :: proc(t: ^testing.T) {
	s := sample()
	defer destroy_store(&s)
	testing.expect_value(t, order(&s, .All), "alice team bob news ")
	testing.expect_value(t, order(&s, .Unread), "alice team ")
	testing.expect_value(t, order(&s, .Groups), "team ")
	testing.expect_value(t, order(&s, .Favorites), "alice ")
	testing.expect_value(t, order(&s, .All, "  EA "), "team ")
	testing.expect_value(t, order(&s, .All, "ATÉ"), "alice ")
	testing.expect_value(t, order(&s, .Groups, "alice"), "")
}

@(test)
messages_are_ordered_by_time_then_arrival :: proc(t: ^testing.T) {
	s: Store
	defer destroy_store(&s)
	append(&s.messages, message("late", "a", 30), message("other", "b", 1), message("tie1", "a", 20))
	append(&s.messages, message("early", "a", 10), message("tie2", "a", 20))
	testing.expect_value(t, ids_in(&s, "a"), "early tie1 tie2 late ")
	testing.expect_value(t, ids_in(&s, "missing"), "")
}

@(test)
sending_moves_the_chat_up :: proc(t: ^testing.T) {
	s := sample()
	defer destroy_store(&s)
	testing.expect_value(t, send_text(&s, "bob", "Hello", "local-1"), Send_Error.None)
	testing.expect_value(t, order(&s, .All), "bob alice team news ")
	testing.expect_value(t, s.chats[0].preview, "Hello")
	testing.expect_value(t, s.messages[0].timestamp, 301)
	testing.expect_value(t, s.messages[0].delivery, Delivery.sending)
}

@(test)
refused_sends_change_nothing :: proc(t: ^testing.T) {
	s := sample()
	defer destroy_store(&s)
	testing.expect_value(t, send_text(&s, "missing", "x", "l"), Send_Error.Unknown_Chat)
	testing.expect_value(t, send_text(&s, "news", "x", "l"), Send_Error.Read_Only_Chat)
	testing.expect_value(t, send_text(&s, "bob", " \n", "l"), Send_Error.Empty_Text)
	testing.expect_value(t, len(s.messages), 0)
	testing.expect_value(t, order(&s, .All), "alice team bob news ")
}

@(test)
an_acknowledgement_replaces_the_local_message_once :: proc(t: ^testing.T) {
	s := sample()
	defer destroy_store(&s)
	send_text(&s, "bob", "Hello", "local-1")
	put_message(&s, "local-1", message("srv", "bob", 305, "Hello"))
	put_message(&s, "local-1", message("srv", "bob", 305, "Hello"))
	testing.expect_value(t, ids_in(&s, "bob"), "srv ")
	testing.expect_value(t, s.messages[0].delivery, Delivery.sent)
	testing.expect_value(t, s.chats[0].last_activity, 305)
}

@(test)
delivery_never_goes_backwards :: proc(t: ^testing.T) {
	s := sample()
	defer destroy_store(&s)
	put_message(&s, nil, message("m", "bob", 1, delivery = .read))
	put_message(&s, nil, message("m", "bob", 1))
	mark_failed(&s, "m")
	mark_failed(&s, "missing")
	testing.expect_value(t, s.messages[0].delivery, Delivery.read)
}

@(test)
an_older_message_does_not_replace_the_preview :: proc(t: ^testing.T) {
	s := sample()
	defer destroy_store(&s)
	put_message(&s, nil, message("old", "alice", 10, "old"))
	testing.expect_value(t, s.chats[1].preview, "Olá, até logo")
	testing.expect_value(t, s.chats[1].last_activity, 300)
}

@(test)
a_new_history_keeps_what_is_still_being_sent :: proc(t: ^testing.T) {
	s := sample()
	defer destroy_store(&s)
	put_message(&s, nil, message("stale", "bob", 90))
	put_message(&s, nil, message("elsewhere", "team", 90))
	send_text(&s, "bob", "Hello", "local-1")
	fresh: [dynamic]Message
	append(&fresh, message("fresh", "bob", 100))
	put_history(&s, "bob", fresh)
	testing.expect_value(t, ids_in(&s, "bob"), "fresh local-1 ")
	testing.expect_value(t, ids_in(&s, "team"), "elsewhere ")
}

@(test)
messages_of_removed_chats_are_forgotten :: proc(t: ^testing.T) {
	s := sample()
	defer destroy_store(&s)
	put_message(&s, nil, message("a", "alice", 1))
	put_message(&s, nil, message("b", "bob", 1))
	put_message(&s, nil, message("c", "never listed", 1))
	testing.expect_value(t, len(s.messages), 2)
	left: [dynamic]Chat
	append(&left, chat("bob", "Bob", 100))
	put_snapshot(&s, left)
	testing.expect_value(t, len(s.messages), 1)
	put_message(&s, nil, message("late", "alice", 9))
	testing.expect_value(t, ids_in(&s, "alice"), "")
	put_snapshot(&s, nil)
	testing.expect_value(t, len(s.messages), 0)
}

@(test)
unread_counts_add_up_and_clear :: proc(t: ^testing.T) {
	s := sample()
	defer destroy_store(&s)
	testing.expect_value(t, total_unread(&s), 7)
	mark_read(&s, "team")
	mark_read(&s, "missing")
	testing.expect_value(t, total_unread(&s), 2)
}
