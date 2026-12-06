import { z } from '@/lib/zod';

/** Length in characters, counted the way the server counts them (Unicode characters, not UTF-16 units). */
export function charCount(value: string): number {
  return Array.from(value).length;
}

/** Trimmed text of `min` to `max` characters (the server's name and token-name rules). */
export function boundedText(min: number, max: number, message: string) {
  return z
    .string()
    .trim()
    .refine((value) => {
      const length = charCount(value);
      return length >= min && length <= max;
    }, message);
}

/**
 * The rules of `validation::new_password` (docs/milestones/M1-identity.md, Passwords): 10 to 200 characters,
 * and not the e-mail address of the account, ignoring case. The server checks them again.
 */
export function newPasswordSchema(
  email: string,
  lengthMessage: string,
  sameAsEmailMessage: string,
) {
  const address = email.trim().toLowerCase();
  return z
    .string()
    .refine((value) => {
      const length = charCount(value);
      return length >= 10 && length <= 200;
    }, lengthMessage)
    .refine((value) => value.toLowerCase() !== address, sameAsEmailMessage);
}

/**
 * True when `value` is one of `options`. Select values reach the handlers as plain strings, so this narrows them to the
 * union before they are stored.
 */
export function isOneOf<T extends string>(options: readonly T[], value: string): value is T {
  return (options as readonly string[]).includes(value);
}
