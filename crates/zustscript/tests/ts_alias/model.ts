// Other names for types (`type Id = number`), in fields, functions and each other: app.zsc names some of them
import type { Id, Nick, Tags } from "./ids.ts";

export type { Id };
export type Ids = Id[];
export type Label = string | undefined;
export type Span = [from: number, to: number];
export type OnPick = (id: Id, tags: Tags) => void;
export type Step = (n: number) => number;
export type Owner = User;
export type Users = readonly User[];
export type Shape = Circle | { kind: "empty"; label?: Label };
export type Figure = Shape;
interface Circle { kind: "circle"; r: Radius }
type Radius = (number);

export interface User { id: Id; name: string; nick?: Nick; tags: Tags }
// (not exported: the .d.ts has it, without the names it uses)
interface Row { id: Id; label: Label; nick?: Nick; on?: OnPick; steps: Step[]; span: Span; users: Users | undefined }
export interface Table { rows: Row[]; owner: Owner; onPick: OnPick; map(id: Id): string }
export interface Props { row: Row; onPick: OnPick; step: (n: number) => Id; pair: [Id, string] }

export type Found = User | null;
export type Loaded = Promise<Found>;
export function find(us: Users, id: Id): Found { return us.find((u) => u.id === id) ?? null; }
export async function load(us: Users, id: Id): Loaded { return find(us, id); }
export function named(name: Label, nick?: Nick): Nick { return nick ?? name ?? null; }
export function each(ids: Ids, f: OnPick): void { ids.forEach((id) => f(id, [`#${id}`])); }
export const twice = (f: Step): Step => (n) => f(f(n));
// (of a function type by name, which may have what one inside another type may not)
type Finder = (us: Users, id: Id, or?: Label) => Label | null;
type ByName = Finder;
export const name_of: ByName = (us, id, or) => find(us, id)?.name ?? or ?? null;
export const LIMIT: Id = 3;
// (its type parameter is not the alias of the name)
export function same<Id>(a: Id, b: Id): boolean { return a === b; }
