// Types outside what zsc reads from TS (tests/errors/ts_*.zsc): each import of one is an error at its place here
export interface Null { name: string | null }
export interface Two { name: string | number }
export type OptTag = { kind?: "a" } | { kind: "b" };
export interface Uni { status: "a" | "b" }
export interface Box<T extends object> { value: T }
export interface Base { id: number }
export interface Sub extends Base { name: string }
export interface When { at: Date }
export interface Method { run(): void }
interface Hidden { x: number }
export interface UsesHidden { h: Hidden }
export type Either = { a: number } | { b: string };
export interface Twice { a: number }
export interface Twice { b: string }
export type Cond = { a: number } extends object ? { b: string } : never;
export type Mixed = "a" | { kind: "b" };
export type BadTag = { kind: "in-progress" } | { kind: "done" };
export type Sameish = "Done" | "done";
type Inter = { kind: "a" } & { extra: number };
export type UsesInter = Inter | { kind: "b" };
export interface Dup { a: number; a: string }
export interface Proto { __proto__: string }
export type OptTagLines = {
  kind?: "a"
} | {
  kind: "b"
};
// other names for types
export type Handler<E extends string> = (event: E) => void;
export type UserId = string & { readonly __brand: "UserId" };
export type OnlyNull = string | null;
export type Later = Promise<string>;
export type Loop = Turn[];
type Turn = [number, Loop];
export type Holes = Maybe[];
type Maybe = string | undefined;
export interface Named { first: Base["id"] }
export type Pick2 = Base["id"];
export type Wide = [W1, W1]; type W1 = [W2, W2]; type W2 = [W3, W3]; type W3 = [W4, W4]; type W4 = [W5, W5];
type W5 = [W6, W6]; type W6 = [W7, W7]; type W7 = [W8, W8]; type W8 = [W9, W9]; type W9 = [number, number];
export interface Calls { on: (id?: number) => void }
// type parameters
export type Unused<T> = number;
export interface List<T> { items: T[]; first?: T }
export type Entry<K, V> = [key: K, value: V];
export interface Few { entry: Entry<string> }
export interface Many { list: List<string, number> }
export interface Plain { base: Base<string> }
export interface Holed { list: List<string | undefined> }
export type Nest<T> = Nest<T>[];
export type Maybe2<T> = T | undefined;
export interface Hole2 { at: Entry<string, Maybe2<number>>[] }
export interface Rename<T> { value: T; kids: List<List<T>> }
export function first<T>(xs: List<T>): T { return xs.items[0]!; }
