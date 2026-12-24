// functions as TypeScript writes them, read by ../api.zsc
import type { User, Role } from "./types.ts";
import type { User as Person } from "./types.js";

export type Shape = { kind: "circle"; r: number } | { kind: "empty" };
export function area(s: Shape): number {
  return s.kind === "circle" ? s.r * s.r * 3 : 0;
}
export function greet(u: User, greeting?: string): string {
  return `${greeting ?? "hi"} ${u.name}`;
}
export const role = (u: User): Role => (u.age > 30 ? "admin" : "guest");
export const older: (u: User, by: number) => User = (u, by) => ({ ...u, age: u.age + by });
export function find(us: readonly User[], name: string): User | undefined {
  return us.find((u) => u.name === name);
}
export function first(s: string): string | null {
  return s === "" ? null : s[0];
}
export async function load(name: string): Promise<User | null> {
  return name === "" ? null : { name, age: 1 };
}
export function each<T>(xs: readonly T[], f: (x: T, i: number) => void): void {
  xs.forEach((x, i) => f(x, i));
}
export function pick<T, U>(x: T, f: (x: T) => U): [T, U] {
  return [x, f(x)];
}
export const sum = (xs: Float64Array, from: number = 10, ...rest: number[]): number => xs.reduce((a, b) => a + b, from) + rest.length;
export function big(n: bigint, sure: boolean): bigint {
  return sure ? n * 2n : n;
}
const hidden = (n: number): number => n + 1;
export { hidden as shown, listed };
function listed({ name }: { name: string } | User): string { return name; }
function plain(n: number): number { return n + 1; }
export { plain };
export const LIMIT = (1 + 2) * 3;

// what is not read
export function untyped(n) { return n; }
export function inferred(n: number) { return n; }
export function mixed(n: number | string): string { return `${n}`; }
export function over(n: number): number;
export function over(n: any): any { return n; }
export function* gen(): Generator<number> { yield 1; }
export function bound<T extends object>(x: T): T { return x; }
export function when(): Date { return new Date(); }
export function onlyNull(s: string | null): string { return s ?? ""; }
export function inner(xs: (string | null)[]): number { return xs.length; }
export function renamed(p: Person): string { return p.name; }
export function isUser(x: User): x is User { return true; }
export function bare(this: User): string { return this.name; }
export function cb(f: (n?: number) => void): void { f(); }
export function indexed(x: User): User["name"] { return x.name; }
