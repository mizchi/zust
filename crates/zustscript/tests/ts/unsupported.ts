// Types outside what zsc reads from TS (tests/errors/ts_*.zsc): each import of one is an error at its place here
export interface Null { name: string | null }
export interface Two { name: string | number }
export type OptTag = { kind?: "a" } | { kind: "b" };
export interface Uni { status: "a" | "b" }
export interface Box<T> { value: T }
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
