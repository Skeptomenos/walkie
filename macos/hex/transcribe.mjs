// The SDK owns desktop discovery and authentication. Never log request data.
import { connect } from "@kitlangton/hex";
import { homedir } from "node:os";
import { join } from "node:path";

let timed = false;
let client;
async function transcribe(data) {
  timed = false;
  client ??= await connect({
    discoveryPath: join(homedir(), "Library/Application Support/Hex/local-api.json"),
    // SDK 0.3.0 predates the segment option in the v2 HTTP protocol.
    async fetch(input, init) {
      const url = new URL(input);
      if (url.protocol !== "http:" || url.hostname !== "127.0.0.1") throw Error();
      const transcribing = url.pathname === "/transcriptions";
      if (transcribing) url.searchParams.set("timestamps", "segment");
      const response = await fetch(url, { ...init, signal: AbortSignal.timeout(15000), redirect: "error" });
      if (transcribing && response.ok) {
        const reply = await response.clone().json();
        timed = reply.timestampGranularity === "segment" && Array.isArray(reply.segments);
      }
      return response;
    },
  });
  const result = await client.transcribe({
    audio: { data, contentType: "audio/wav" },
    model: "cohere_transcribe_2", language: "de",
  });
  if (!timed || typeof result.transcript !== "string") throw Error();
  process.stdout.write(JSON.stringify({ transcript: result.transcript }) + "\n");
}

async function main() {
  const header = Buffer.alloc(44);
  let data = header, used = 0;
  for await (const chunk of process.stdin) {
    let offset = 0;
    while (offset < chunk.length) {
      const n = chunk.copy(data, used, offset);
      used += n;
      offset += n;
      if (used !== data.length) continue;
      if (data === header) {
        const length = header.readUInt32LE(40);
        if (!length || length > 6750000) throw Error();
        data = Buffer.alloc(length + 44);
        header.copy(data);
      } else {
        const deadline = setTimeout(() => process.exit(1), 20000);
        await transcribe(data);
        clearTimeout(deadline);
        data = header;
        used = 0;
      }
    }
  }
}

main().catch(() => process.exit(1));
