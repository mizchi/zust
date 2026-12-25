import type { Handler, Maybe, Page, Pair } from "./page.ts";

export interface User { id: number; name: string }
interface Ok<T> { kind: "ok"; value: T }
type Failed<E> = { kind: "failed"; error: E };
interface Refusal<E> { kind: "refused"; why: E }
type Refused = Refusal<string>;
export type Res<T, E = string> = Ok<T> | Failed<E>;
// (another name of a union, and one of a record, with their arguments)
export type Saved = Res<User>;
export type Users = Page<User>;
export type Visit<T> = (page: Page<T>, at: Pair<number>) => Maybe2<T>;
type Maybe2<T> = T[];
// (not exported: the .d.ts has them, with their defaults written out)
interface Cell<T = User> { value: T; on: Handler<T>; range: Pair<T>; note?: Maybe<Maybe<string>>; more?: Cell<T>; owner?: Cell }
type State<T> = Refused | { kind: "at"; cell: Cell<T> };
export interface Grid { cells: Cell<number>[]; state: State<string>; onKey: Handler; page: Page<Pair<string, number>> }

export function pageOf<T>(items: readonly T[], first?: Maybe<T>): Page<T> { return { items, first: first ?? null }; }
export function mapPage<T, U>(p: Page<T>, f: (x: T) => U): Page<U> { return { items: p.items.map(f), next: p.next && mapPage(p.next, f) }; }
export function run<T>(f: Task<T>): Res<T> { try { return { kind: "ok", value: f() }; } catch (e) { return { kind: "failed", error: String(e) }; } }
type Task<R> = () => R;
export function twice(f: Task<void>): void { f(); f(); }
type Loaded<T> = Promise<Page<T> | null>;
export async function load<T>(xs: readonly T[]): Loaded<T> { return xs.length ? { items: xs } : null; }
export const parse: Conv<string, number> = (s) => Number(s);
type Conv<A, B> = (from: A) => B;
