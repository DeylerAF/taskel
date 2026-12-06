import assert from 'node:assert/strict';
import { describe, test } from 'node:test';
import { EventStreamParser, readEventStream, type StreamEvent } from './sse.ts';

// The reader of the answer of the ticket assistant (docs/milestones/M6-assistant.md, "The event stream"). The answer comes in
// pieces that can end anywhere, so the same events must come out whatever the cuts are.

/** The events of a text that is read in one piece, and then at the end of the stream. */
function parseWhole(text: string): StreamEvent[] {
  return parseCut(text, []);
}

/** The events of a text that is read in the pieces that the cut positions make, then at the end of the stream. */
function parseCut(text: string, cuts: number[]): StreamEvent[] {
  const parser = new EventStreamParser();
  const events: StreamEvent[] = [];
  let from = 0;
  for (const cut of [...cuts, text.length]) {
    events.push(...parser.push(text.slice(from, cut)));
    from = cut;
  }
  events.push(...parser.finish());
  return events;
}

/** A stream of the given byte pieces. */
function streamOf(pieces: Uint8Array[]): ReadableStream<Uint8Array> {
  return new ReadableStream<Uint8Array>({
    start(controller) {
      for (const piece of pieces) {
        controller.enqueue(piece);
      }
      controller.close();
    },
  });
}

/** Every event that a stream gives, in order. */
async function collect(body: ReadableStream<Uint8Array>): Promise<StreamEvent[]> {
  const events: StreamEvent[] = [];
  await readEventStream(body, (event) => events.push(event));
  return events;
}

// Two events with CRLF line ends, a comment (the keep-alive of the server), one event with two data lines and a name-less one.
const SAMPLE =
  'event: text\r\ndata: {"text":"Hola"}\r\n\r\n: keep-alive\n\nevent: draft\ndata: {"a":1}\ndata: {"b":2}\n\ndata: fin\n\n';

describe('the events of a stream', () => {
  test('names the events, joins their data lines and skips comments and empty events', () => {
    assert.deepEqual(parseWhole(SAMPLE), [
      { event: 'text', data: '{"text":"Hola"}' },
      { event: 'draft', data: '{"a":1}\n{"b":2}' },
      { event: 'message', data: 'fin' },
    ]);
  });

  test('gives the same events however the text is cut, at every position', () => {
    const whole = parseWhole(SAMPLE);
    for (let cut = 0; cut <= SAMPLE.length; cut += 1) {
      assert.deepEqual(parseCut(SAMPLE, [cut]), whole, `a cut at ${cut}`);
    }
  });

  test('keeps a CR at the end of a piece for the LF that may follow it', () => {
    assert.deepEqual(parseCut('data: a\r\n\r\n', [7]), [{ event: 'message', data: 'a' }]);
    assert.deepEqual(parseCut('data: a\r\n\r\n', [8]), [{ event: 'message', data: 'a' }]);
    // A lone CR is a line end of its own, as the standard says.
    assert.deepEqual(parseWhole('data: a\r\rdata: b\r\r'), [
      { event: 'message', data: 'a' },
      { event: 'message', data: 'b' },
    ]);
  });

  test('keeps everything after the first colon of a field, and drops one space after it', () => {
    assert.deepEqual(parseWhole('data:a:b\n\ndata:  two\n\n'), [
      { event: 'message', data: 'a:b' },
      { event: 'message', data: ' two' },
    ]);
  });

  test('dispatches no event without data, and no event whose blank line never comes', () => {
    assert.deepEqual(parseWhole('event: text\n\n'), []);
    const parser = new EventStreamParser();
    assert.deepEqual(parser.push('data: cut short\n'), []);
    assert.deepEqual(parser.push('data: again\n'), []);
    assert.deepEqual(parser.finish(), []);
  });

  test('closes its last line when the stream ends on a CR, and drops an unfinished event', () => {
    assert.deepEqual(parseWhole('data: last\r\r'), [{ event: 'message', data: 'last' }]);
    assert.deepEqual(parseWhole('data: a\n\ndata: unfinished\n'), [
      { event: 'message', data: 'a' },
    ]);
  });

  test('reads the bytes of a stream whatever the chunks, and keeps a character that a chunk cuts in two', async () => {
    const bytes = new TextEncoder().encode('event: text\ndata: {"text":"ñ€😀"}\n\n');
    for (let cut = 1; cut < bytes.length; cut += 1) {
      const events = await collect(streamOf([bytes.slice(0, cut), bytes.slice(cut)]));
      assert.deepEqual(events, [{ event: 'text', data: '{"text":"ñ€😀"}' }], `a cut at ${cut}`);
    }
  });

  test('rejects when the stream fails, so that an interrupted answer is told apart from a finished one', async () => {
    // The piece comes on the first read and the failure on the second: an error discards the chunks still queued.
    let reads = 0;
    const failing = new ReadableStream<Uint8Array>({
      pull(controller) {
        reads += 1;
        if (reads === 1) {
          controller.enqueue(new TextEncoder().encode('event: text\ndata: {"text":"a"}\n\n'));
        } else {
          controller.error(new Error('the connection dropped'));
        }
      },
    });
    const seen: StreamEvent[] = [];
    await assert.rejects(
      readEventStream(failing, (event) => seen.push(event)),
      /the connection dropped/,
    );
    assert.deepEqual(seen, [{ event: 'text', data: '{"text":"a"}' }]);
  });
});
