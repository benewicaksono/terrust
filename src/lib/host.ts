import { Channel, invoke } from "@tauri-apps/api/core";
import { api, type Ran } from "./api";

/** Quote a value for a POSIX shell. */
export function shq(value: string): string {
  return "'" + value.replace(/'/g, "'\\''") + "'";
}

/**
 * A command session on one server (its own SSH connection), used by the
 * Server, Docker and Fleet views. Reconnects once if the connection dropped.
 */
export class Host {
  id: string | null = null;
  private opening: Promise<string> | null = null;
  private closed = false;

  constructor(public profileId: string) {}

  async open(): Promise<string> {
    if (this.id) return this.id;
    if (this.closed) throw new Error("This view was closed");
    this.opening ??= api.hostOpen(this.profileId).finally(() => (this.opening = null));
    const id = await this.opening;
    // Closed while connecting: release the new session straight away.
    if (this.closed) {
      api.svcClose(id).catch(() => {});
      throw new Error("This view was closed");
    }
    this.id = id;
    return id;
  }

  private async with<T>(work: (id: string) => Promise<T>): Promise<T> {
    const id = await this.open();
    try {
      return await work(id);
    } catch (e) {
      if (!String(e).startsWith("SESSION_CLOSED")) throw e;
      this.id = null;
      return await work(await this.open());
    }
  }

  run(cmd: string, options: { sudo?: boolean; input?: string } = {}): Promise<Ran> {
    return this.with((id) => api.svcExec(id, cmd, !!options.sudo, options.input ?? ""));
  }

  /** Run and fail with the command's own output when it exits non-zero. */
  async ok(cmd: string, options: { sudo?: boolean; input?: string } = {}): Promise<string> {
    const r = await this.run(cmd, options);
    if (r.code !== 0) throw new Error(r.out || `The command failed (exit code ${r.code})`);
    return r.out;
  }

  /** Follow a long-running command's output; returns a function that stops it. */
  async stream(cmd: string, sudo: boolean, onText: (text: string) => void): Promise<() => void> {
    const sink = new Channel<string>();
    sink.onmessage = onText;
    const followId = await this.with((id) => invoke<string>("svc_stream", { id, cmd, sudo, sink }));
    return () => {
      api.svcUnfollow(followId).catch(() => {});
    };
  }

  close() {
    this.closed = true;
    if (this.id) api.svcClose(this.id).catch(() => {});
    this.id = null;
  }
}
