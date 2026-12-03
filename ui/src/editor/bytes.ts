// Text in, text out: the editor holds the file without its byte-order mark and with one kind of line ending, and
// writes both back, so a save is exactly the buffer.

export interface DocText {
  bom: boolean;
  eol: '\n' | '\r\n';
  /** The text the editor shows, with the byte-order mark removed. */
  text: string;
}

export function parseDocText(content: string): DocText {
  const bom = content.startsWith('﻿');
  const text = bom ? content.slice(1) : content;
  const crlf = (text.match(/\r\n/g) ?? []).length;
  const lf = (text.match(/\n/g) ?? []).length - crlf;
  return { bom, eol: crlf > 0 && crlf >= lf ? '\r\n' : '\n', text };
}

export function countWords(text: string): number {
  const words = text.match(/\S+/g);
  return words ? words.length : 0;
}
