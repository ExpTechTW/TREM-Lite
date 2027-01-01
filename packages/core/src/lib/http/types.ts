/** What the HTTP layer takes and gives. */

export type HttpMethod = "GET" | "HEAD" | "POST" | "PUT" | "DELETE";

export interface HttpOptions {
  method?: HttpMethod;
  headers?: Record<string, string>;
  /** Abort after this many ms. */
  timeout?: number;
  signal?: AbortSignal;
  /**
   * Allow the browser's HTTP cache to keep and revalidate the response.
   * Defaults to `true`.
   *
   * Pass `false` only for payloads that change on every request — the 1 Hz
   * rts/eew pollers and the node health probes — where a stored copy can never
   * be revalidated and would only evict entries that can.
   */
  store?: boolean;
  /**
   * Serve a stored copy without asking the server while it is younger than
   * this many ms — for content known not to change, whatever its headers say
   * (the map tiles). A server's own `max-age` is honoured without it.
   */
  maxAge?: number;
}

/** What is known of a response besides its body. */
export interface HttpMeta {
  status: number;
  ok: boolean;
  url: string;
  headers: Record<string, string>;
  /** The body is a kept copy (keptCopies.ts). */
  fromCache: boolean;
}

export type HttpErrorKind = "TIMEOUT" | "NETWORK_ERROR" | "ABORTED";

export class HttpError extends Error {
  readonly type: HttpErrorKind;

  constructor(message: string, type: HttpErrorKind) {
    super(message);
    this.name = "HttpError";
    this.type = type;
  }
}

/** One decoder for every body: a call without `stream` starts afresh. */
const utf8 = new TextDecoder();

/**
 * A `Response`-shaped result. The surface is deliberately the subset of the
 * DOM `Response` that the app actually uses.
 */
export class HttpResponse {
  readonly status: number;
  readonly ok: boolean;
  readonly url: string;
  readonly headers: Record<string, string>;
  readonly fromCache: boolean;
  readonly bytes: Uint8Array;

  constructor(meta: HttpMeta, bytes: Uint8Array) {
    this.status = meta.status;
    this.ok = meta.ok;
    this.url = meta.url;
    this.headers = meta.headers;
    this.fromCache = meta.fromCache;
    this.bytes = bytes;
  }

  arrayBuffer(): Promise<ArrayBuffer> {
    // Slice so the caller can't observe (or detach) the backing buffer when
    // the view is a window onto a larger allocation.
    return Promise.resolve(
      this.bytes.buffer.slice(
        this.bytes.byteOffset,
        this.bytes.byteOffset + this.bytes.byteLength,
      ) as ArrayBuffer,
    );
  }

  text(): Promise<string> {
    return Promise.resolve(utf8.decode(this.bytes));
  }

  async json<T = unknown>(): Promise<T> {
    return JSON.parse(await this.text()) as T;
  }
}
