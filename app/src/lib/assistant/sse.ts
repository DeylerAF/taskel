// The reader of a `text/event-stream` answer (the event stream format of the WHATWG HTML standard), used for the answer of a
// message of the ticket assistant (docs/milestones/M6-assistant.md, "The event stream"). The request is a POST with the bearer
// header, so the browser's EventSource cannot send it: the app reads the body of the answer itself.
//
// This module imports nothing, so the node tests (`pnpm -C app test`) run it as it is.

/** One event of the stream: its name (`message` when it names none) and its data, as text. */
export interface StreamEvent {
  event: string;
  data: string;
}

/**
 * Turns the text of a stream into events. The text comes in pieces, and a piece can end anywhere: inside a line, between the CR
 * and the LF of one line end, or inside an event. `push` returns the events that the pieces so far complete.
 */
export class EventStreamParser {
  /** The text after the last complete line, which the next piece continues. */
  private pending = '';
  private eventName = '';
  private dataLines: string[] = [];

  push(piece: string): StreamEvent[] {
    this.pending += piece;
    const events: StreamEvent[] = [];
    let start = 0;
    let index = 0;
    while (index < this.pending.length) {
      const char = this.pending.charAt(index);
      if (char !== '\r' && char !== '\n') {
        index += 1;
        continue;
      }
      // A CR at the very end may be the first half of a CRLF: the line is not complete until the next piece shows it.
      if (char === '\r' && index + 1 === this.pending.length) {
        break;
      }
      const line = this.pending.slice(start, index);
      index += char === '\r' && this.pending.charAt(index + 1) === '\n' ? 2 : 1;
      start = index;
      this.readLine(line, events);
    }
    this.pending = this.pending.slice(start);
    return events;
  }

  /**
   * The end of the stream. A CR that ends it closes its line, which may dispatch the last event. An event that has no blank line
   * after it is dropped, as the standard says.
   */
  finish(): StreamEvent[] {
    const events = this.pending.endsWith('\r') ? this.push('\n') : [];
    this.pending = '';
    this.eventName = '';
    this.dataLines = [];
    return events;
  }

  private readLine(line: string, events: StreamEvent[]): void {
    if (line === '') {
      // A blank line ends the event. An event without data is not dispatched (the standard says so).
      if (this.dataLines.length > 0) {
        events.push({ event: this.eventName || 'message', data: this.dataLines.join('\n') });
      }
      this.eventName = '';
      this.dataLines = [];
      return;
    }
    if (line.startsWith(':')) {
      return; // a comment, such as the keep-alive line of the server
    }
    const colon = line.indexOf(':');
    const field = colon === -1 ? line : line.slice(0, colon);
    let value = colon === -1 ? '' : line.slice(colon + 1);
    if (value.startsWith(' ')) {
      value = value.slice(1);
    }
    if (field === 'event') {
      this.eventName = value;
    } else if (field === 'data') {
      this.dataLines.push(value);
    }
    // `id` and `retry` are not used by the assistant, and other fields are ignored, as the standard says.
  }
}

/**
 * Reads a whole answer and calls `onEvent` for each event, in order, until the stream ends. The bytes are decoded as UTF-8 in
 * pieces, so a character cut by a chunk boundary is kept. A read that fails (the connection drops, the request is aborted)
 * rejects; an event that is still open at the end of the stream is dropped, as the standard says.
 */
export async function readEventStream(
  body: ReadableStream<Uint8Array>,
  onEvent: (event: StreamEvent) => void,
): Promise<void> {
  const reader = body.getReader();
  const decoder = new TextDecoder('utf-8');
  const parser = new EventStreamParser();
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) {
        break;
      }
      for (const event of parser.push(decoder.decode(value, { stream: true }))) {
        onEvent(event);
      }
    }
    for (const event of parser.push(decoder.decode())) {
      onEvent(event);
    }
    for (const event of parser.finish()) {
      onEvent(event);
    }
  } catch (error) {
    await reader.cancel().catch(() => undefined);
    throw error;
  }
}
