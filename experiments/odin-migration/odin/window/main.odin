// The `zapfast` window over the Rust worker in `blood-migration/bridge/rust`:
// microui decides what to draw, raylib opens the window and draws it.
//
// An argument is the worker's configuration, as JSON. Exits 2 without a window
// and 3 when the worker did not start or stop.
package window

import "core:os"
import "core:strings"
import "core:sync"
import "core:thread"
import "core:time"
import "core:unicode/utf8"
import mu "vendor:microui"
import rl "vendor:raylib"

import app "../zapfast"
import "../bridge"

when ODIN_OS == .Windows {
	foreign import glfw "vendor:raylib/windows/raylib.lib"
} else when ODIN_OS == .Linux && ODIN_ARCH == .amd64 {
	foreign import glfw "vendor:raylib/linux/libraylib.a"
} else when ODIN_OS == .Linux {
	foreign import glfw "vendor:raylib/linux-arm64/libraylib.a"
} else {
	foreign import glfw "vendor:raylib/macos/libraylib.a"
}

// Two things raylib lacks and the GLFW inside it has: ending the sleep until
// there is input, from any thread, and hearing every click. raylib only tells
// what changed from frame to frame, so a click shorter than one would be lost.
Mouse_Callback :: #type proc "c" (window: rawptr, button, action, mods: i32)
@(default_calling_convention = "c")
foreign glfw {
	glfwPostEmptyEvent :: proc() ---
	glfwGetCurrentContext :: proc() -> rawptr ---
	glfwSetMouseButtonCallback :: proc(window: rawptr, callback: Mouse_Callback) -> Mouse_Callback ---
}

// The left button going down and up since the last frame.
Clicks :: struct {
	raylib: Mouse_Callback,
	down:   [16]bool,
	count:  int,
	held:   bool,
}
clicks: Clicks

on_mouse_button :: proc "c" (window: rawptr, button, action, mods: i32) {
	if clicks.raylib != nil {clicks.raylib(window, button, action, mods)}
	if button != 0 || clicks.count == len(clicks.down) {return}
	clicks.down[clicks.count] = action == 1
	clicks.count += 1
}

FONT_SIZE :: 16
SETTLE :: 3

Text :: struct {
	font:    rl.Font,
	// raylib looks a glyph up by scanning them all; measuring text does that
	// for every character of every frame.
	advance: map[rune]f32,
}
text: Text

// Wakes the loop: often while an answer is due, four times a second otherwise.
Ticker :: struct {
	waiting: bool,
	stop:    bool,
	changed: sync.Sema,
}

main :: proc() {os.exit(run())}

run :: proc() -> int {
	worker, status := bridge.open(len(os.args) > 1 ? os.args[1] : "")
	if status != .Ok {return 3}
	code := show(worker)
	return bridge.destroy(worker) == .Ok ? code : 3
}

show :: proc(worker: u64) -> int {
	rl.SetTraceLogLevel(.WARNING)
	rl.SetConfigFlags({.WINDOW_RESIZABLE, .VSYNC_HINT})
	rl.InitWindow(980, 620, "ZapFast × Odin")
	if !rl.IsWindowReady() {return 2}
	defer rl.CloseWindow()
	clicks.raylib = glfwSetMouseButtonCallback(glfwGetCurrentContext(), on_mouse_button)
	rl.SetExitKey(.KEY_NULL)
	rl.SetWindowMinSize(700, 400)
	load_text()
	defer {
		rl.UnloadFont(text.font)
		delete(text.advance)
	}

	ctx := new(mu.Context)
	defer free(ctx)
	mu.init(ctx, set_clipboard, get_clipboard)
	app.init_view(ctx)
	defer app.destroy_view(ctx)
	ctx.text_width = text_width
	ctx.text_height = proc(_: mu.Font) -> i32 {return FONT_SIZE + 2}
	ctx.style.size.y = FONT_SIZE + 2

	state := new(app.State)
	defer free(state)
	defer app.destroy_state(state)

	ticker: Ticker
	ticker.waiting = true
	ticking := thread.create_and_start_with_poly_data(&ticker, tick)
	defer {
		sync.atomic_store(&ticker.stop, true)
		sync.sema_post(&ticker.changed)
		thread.destroy(ticking)
	}

	// From here on `EndDrawing` and `PollInputEvents` sleep until something comes.
	rl.EnableEventWaiting()
	// microui settles a frame after the change that moved something.
	frames := SETTLE
	for !state.quit && !rl.WindowShouldClose() {
		free_all(context.temp_allocator)
		if bridge.sync(state, worker) {frames = SETTLE}
		if frames > 0 {
			app.view(ctx, state, rl.GetScreenWidth(), rl.GetScreenHeight())
			waiting := app.is_waiting(state)
			if waiting != sync.atomic_exchange(&ticker.waiting, waiting) {sync.sema_post(&ticker.changed)}
			frames -= 1
			if frames > 0 || len(state.outbox) > 0 {glfwPostEmptyEvent()}
			paint(ctx)
		} else {
			rl.PollInputEvents()
		}
		if feed(ctx) {frames = SETTLE}
	}
	// The worker winds down while the window goes.
	return bridge.shutdown(worker) == .Ok ? 0 : 3
}

tick :: proc(t: ^Ticker) {
	for !sync.atomic_load(&t.stop) {
		every := sync.atomic_load(&t.waiting) ? 15 * time.Millisecond : 250 * time.Millisecond
		if !sync.sema_wait_with_timeout(&t.changed, every) {glfwPostEmptyEvent()}
	}
}

// Hands raylib's input to microui. Returns whether there was any.
feed :: proc(ctx: ^mu.Context) -> (any: bool) {
	at := rl.GetMousePosition()
	x, y := i32(at.x), i32(at.y)
	moved := ctx.mouse_pos != {x, y}
	any = moved || rl.IsWindowResized()
	mu.input_mouse_move(ctx, x, y)
	// microui ignores a press on what the pointer was not over a frame before,
	// so a pointer that jumps and clicks at once is shown to it first.
	clicks.held = moved && clicks.count > 0 && !clicks.held
	if !clicks.held {
		for down in clicks.down[:clicks.count] {
			if down {mu.input_mouse_down(ctx, x, y, .LEFT)} else {mu.input_mouse_up(ctx, x, y, .LEFT)}
			any = true
		}
		clicks.count = 0
	}
	if wheel := rl.GetMouseWheelMove(); wheel != 0 {
		mu.input_scroll(ctx, 0, i32(wheel * -60))
		any = true
	}
	for r := rl.GetCharPressed(); r != 0; r = rl.GetCharPressed() {
		bytes, size := utf8.encode_rune(r)
		mu.input_text(ctx, string(bytes[:size]))
		any = true
	}
	@(static, rodata)
	keys := [?]struct {
		from: rl.KeyboardKey,
		to:   mu.Key,
	} {
		{.LEFT_SHIFT, .SHIFT},
		{.RIGHT_SHIFT, .SHIFT},
		{.LEFT_CONTROL, .CTRL},
		{.RIGHT_CONTROL, .CTRL},
		{.LEFT_ALT, .ALT},
		{.BACKSPACE, .BACKSPACE},
		{.DELETE, .DELETE},
		{.ENTER, .RETURN},
		{.KP_ENTER, .RETURN},
		{.LEFT, .LEFT},
		{.RIGHT, .RIGHT},
		{.HOME, .HOME},
		{.END, .END},
		{.A, .A},
		{.X, .X},
		{.C, .C},
		{.V, .V},
	}
	// The queue also holds keys released before this frame looked.
	for pressed := rl.GetKeyPressed(); pressed != .KEY_NULL; pressed = rl.GetKeyPressed() {
		for key in keys {
			if key.from == pressed {mu.input_key_down(ctx, key.to)}
		}
		any = true
	}
	for key in keys {
		if rl.IsKeyPressedRepeat(key.from) {
			mu.input_key_down(ctx, key.to)
			any = true
		}
		if rl.IsKeyReleased(key.from) {mu.input_key_up(ctx, key.to)}
	}
	return
}

paint :: proc(ctx: ^mu.Context) {
	rl.BeginDrawing()
	rl.ClearBackground(rl.BLACK)
	command: ^mu.Command
	for variant in mu.next_command_iterator(ctx, &command) {
		switch c in variant {
		case ^mu.Command_Text:
			str := strings.clone_to_cstring(c.str, context.temp_allocator)
			rl.DrawTextEx(text.font, str, {f32(c.pos.x), f32(c.pos.y)}, FONT_SIZE, 0, transmute(rl.Color)c.color)
		case ^mu.Command_Rect:
			rl.DrawRectangle(c.rect.x, c.rect.y, c.rect.w, c.rect.h, transmute(rl.Color)c.color)
		case ^mu.Command_Clip:
			rl.EndScissorMode()
			rl.BeginScissorMode(c.rect.x, c.rect.y, c.rect.w, c.rect.h)
		case ^mu.Command_Icon, ^mu.Command_Jump:
		// No icon is used, and the iterator follows the jumps.
		}
	}
	rl.EndScissorMode()
	rl.EndDrawing()
}

// Loads the first interface font found, for the characters below. Whatever is
// missing shows as "?": raylib neither shapes text nor falls back to another
// font, so there is no emoji, Arabic, Hindi or Chinese.
load_text :: proc() {
	characters: [dynamic]rune
	defer delete(characters)
	for r in rune(0x20) ..< rune(0x17f) {append(&characters, r)}
	for r in rune(0x370) ..< rune(0x460) {append(&characters, r)}
	for r in rune(0x2010) ..< rune(0x2027) {append(&characters, r)}
	append(&characters, '€')
	for path in ([]string {
			os.get_env("ZAPFAST_FONT", context.temp_allocator),
			"/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
			"/usr/share/fonts/TTF/DejaVuSans.ttf",
			"/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
			"/System/Library/Fonts/Supplemental/Arial.ttf",
			"C:/Windows/Fonts/segoeui.ttf",
		}) {
		if path == "" || !os.exists(path) {continue}
		text.font = rl.LoadFontEx(strings.clone_to_cstring(path, context.temp_allocator), FONT_SIZE, raw_data(characters), i32(len(characters)))
		break
	}
	if text.font.glyphCount == 0 {text.font = rl.GetFontDefault()}
	scale := f32(FONT_SIZE) / f32(text.font.baseSize)
	for glyph, ix in text.font.glyphs[:text.font.glyphCount] {
		width := glyph.advanceX > 0 ? f32(glyph.advanceX) : text.font.recs[ix].width
		text.advance[glyph.value] = width * scale
	}
}

text_width :: proc(_: mu.Font, str: string) -> i32 {
	width: f32
	for r in str {width += text.advance[r] or_else text.advance['?']}
	return i32(width + 0.5)
}

set_clipboard :: proc(_: rawptr, str: string) -> bool {
	rl.SetClipboardText(strings.clone_to_cstring(str, context.temp_allocator))
	return true
}

get_clipboard :: proc(_: rawptr) -> (string, bool) {
	str := rl.GetClipboardText()
	return string(str), str != nil
}
