// The plugin every OpenCode session tsumugi starts loads. tsumugi writes it
// afresh into its state folder before each session, so a change made to the
// copy there is lost.
//
// It runs in the server OpenCode starts for the one session's interface. It
// hands the session the messages other sessions send it, and gives the
// commands the session runs back the folders an account of its own moved
// OpenCode's away from, and tells tsumugi of each file its tools write.

import { spawn } from "node:child_process";

const TSUMUGI = "@TSUMUGI@";

/** The variable tsumugi names the conversation the interface opens in. */
const SESSION = "@SESSION@";

/** The prefix tsumugi keeps a variable's value from outside an account under. */
const OUTSIDE = "@OUTSIDE@";

/** How long to wait before listening again once the listener has ended. */
const AGAIN_MS = 5000;

/** How often a message waiting for a conversation not yet made is tried again. */
const RETRY_MS = 2000;

export default {
	id: "tsumugi",
	async setup(ctx) {
		const state = {
			// The conversation the interface shows: the one tsumugi chose, until
			// the user opens a new one.
			session: process.env[SESSION] || undefined,
			waiting: [],
			handing: false,
			busy: undefined,
			listener: undefined,
			stopped: false,
		};
		await ctx.shell.hook("create.before", (event) => {
			for (const [name, value] of Object.entries(event.env)) {
				if (!name.startsWith(OUTSIDE)) continue;
				const outside = name.slice(OUTSIDE.length);
				if (value === "") delete event.env[outside];
				else event.env[outside] = value;
				delete event.env[name];
			}
		});
		// Only a session tsumugi keeps a record of carries the credential its
		// server acts with; any other OpenCode tells tsumugi nothing.
		const delegated = Boolean(process.env.TSUMUGI_DELEGATION_TOKEN && process.env.TSUMUGI_DELEGATION_ROOT);
		if (delegated && ctx.tool?.hook) {
			await follow(ctx, state);
		}
		const controller = new AbortController();
		(async () => {
			for await (const event of ctx.event.subscribe({ signal: controller.signal })) {
				if (event.type === "session.created" && event.data && !event.data.parentID) {
					state.session = event.data.sessionID ?? state.session;
				}
				if (delegated && event.type === "session.status" && state.session && event.data?.sessionID === state.session) {
					if (event.data.status?.type === "busy") {
						state.busy = state.session;
					} else if (event.data.status?.type === "idle" && state.busy === state.session) {
						state.busy = undefined;
						await tell("hook", { hook_event_name: "TurnSnapshot" });
					}
				}
				if (event.type.startsWith("session.")) hand(ctx, state);
			}
		})().catch(() => {});
		const timer = setInterval(() => hand(ctx, state), RETRY_MS);
		if (delegated) {
			listen(ctx, state);
		}
		return () => {
			state.stopped = true;
			controller.abort();
			clearInterval(timer);
			state.listener?.kill();
		};
	},
};

/** How long tsumugi is waited for before the tool goes on without it. */
const WRITING_MS = 5000;

/** How many writes have been told, which names each one's call. */
let writes = 0;

/**
 * The files the tool `tool` writes, run with `input`: the one a tool that
 * writes a file names, or every file a patch adds, updates, deletes or moves
 * to; none for a tool that writes no file.
 */
function writtenBy(tool, input) {
	if (tool === "patch" || tool === "apply_patch") {
		const text = typeof input?.patchText === "string" ? input.patchText : "";
		return [...text.matchAll(/^\*\*\* (?:Add File|Update File|Delete File|Move to): (.+)$/gm)].map((m) => m[1].trim());
	}
	if (tool === "edit" || tool === "write" || tool === "multiedit") {
		const path = input?.path ?? input?.filePath;
		return typeof path === "string" ? [path] : [];
	}
	return [];
}

/**
 * Tells tsumugi of each file one of OpenCode's tools is about to write and
 * has written, so the lines it changes are marked the session's, and of
 * each plan its todo tool wrote, which tsumugi follows onto the timeline.
 * OpenCode names no call to its hooks, so a write is tied to the next one
 * ended of the same tool.
 */
async function follow(ctx, state) {
	const running = [];
	const planned = [];
	await ctx.tool.hook("execute.before", async (event) => {
		if (event.tool === "todowrite") planned.push(event.input);
		const paths = writtenBy(event.tool, event.input);
		if (paths.length === 0) return;
		const write = { tool: event.tool, call: `opencode-${process.pid}-${++writes}`, paths };
		running.push(write);
		await tell("writing", { call: write.call, done: false, cwd: process.cwd(), paths });
	});
	await ctx.tool.hook("execute.after", async (event) => {
		if (event.tool === "todowrite") {
			const before = planned.shift();
			const input = event.input ?? before;
			// A todo list a subagent keeps, or one that failed, is not the plan.
			const mine = !event.sessionID || !state.session || event.sessionID === state.session;
			const failed = event.status === "error" || event.status === "failed";
			if (input && mine && !failed) await tell("plan", { tool: event.tool, input });
			return;
		}
		const at = running.findIndex((write) => write.tool === event.tool);
		if (at < 0) return;
		const [write] = running.splice(at, 1);
		await tell("writing", { call: write.call, done: true, cwd: process.cwd(), paths: write.paths });
	});
}

/**
 * Tells tsumugi of a tool write, a plan written or the end of the displayed
 * session's turn.
 */
function tell(verb, told) {
	return new Promise((resolve) => {
		const child = spawn(TSUMUGI, ["mcp", verb], { stdio: ["pipe", "ignore", "ignore"] });
		const timer = setTimeout(() => child.kill(), WRITING_MS);
		const end = () => {
			clearTimeout(timer);
			resolve();
		};
		child.on("error", end);
		child.on("exit", end);
		child.stdin.on("error", () => {});
		child.stdin.end(JSON.stringify(told));
	});
}

/**
 * Hands the conversation the interface shows each message heard, as the
 * user's, queued behind the turn running. One the conversation cannot take
 * yet, as it is made only once its first prompt is sent, waits.
 */
async function hand(ctx, state) {
	if (state.handing || !state.session) return;
	state.handing = true;
	try {
		while (state.waiting.length > 0) {
			const { id, text } = state.waiting[0];
			// OpenCode takes a message whose id it holds as already taken, so
			// one tried again after a call that failed past taking it is not
			// handed twice.
			await ctx.session.prompt({ sessionID: state.session, id, text, delivery: "queue" });
			state.waiting.shift();
		}
	} catch {
	} finally {
		state.handing = false;
	}
}

/** The id of a message heard now, in the form OpenCode makes its own. */
function messageID() {
	const now = BigInt(Date.now()) * 0x1000n + BigInt(++heard % 0x1000);
	const time = now.toString(16).padStart(12, "0").slice(-12);
	const letters = Array.from(crypto.getRandomValues(new Uint8Array(14)), (byte) => LETTERS[byte % LETTERS.length]);
	return `msg_${time}${letters.join("")}`;
}

const LETTERS = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/** How many messages have been heard, which tells apart ids made in one millisecond. */
let heard = 0;

/**
 * Hears the messages other sessions send this one through tsumugi's server,
 * as Claude Code hears them through its channel. The server takes a message
 * as received once it has written it here.
 */
function listen(ctx, state) {
	if (state.stopped) return;
	const child = spawn(TSUMUGI, ["mcp", "--channel"], { stdio: ["pipe", "pipe", "ignore"] });
	state.listener = child;
	const send = (message) => child.stdin.write(`${JSON.stringify(message)}\n`);
	child.on("error", () => {});
	child.stdin.on("error", () => {});
	// A failed spawn closes the pipes without emitting an exit event.
	child.once("close", () => {
		state.listener = undefined;
		if (!state.stopped) setTimeout(() => state.listener ?? listen(ctx, state), AGAIN_MS).unref();
	});
	send({
		jsonrpc: "2.0",
		id: 1,
		method: "initialize",
		params: {
			protocolVersion: "2025-06-18",
			capabilities: {},
			clientInfo: { name: "tsumugi-opencode", version: "1" },
		},
	});
	let buffered = "";
	child.stdout.setEncoding("utf8");
	child.stdout.on("data", (chunk) => {
		buffered += chunk;
		for (let at = buffered.indexOf("\n"); at >= 0; at = buffered.indexOf("\n")) {
			const line = buffered.slice(0, at);
			buffered = buffered.slice(at + 1);
			let message;
			try {
				message = JSON.parse(line);
			} catch {
				continue;
			}
			if (message.id === 1) {
				send({ jsonrpc: "2.0", method: "notifications/initialized" });
			} else if (
				message.method === "notifications/claude/channel" &&
				typeof message.params?.content === "string"
			) {
				state.waiting.push({ id: messageID(), text: message.params.content });
				hand(ctx, state);
			}
		}
	});
}
