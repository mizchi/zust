// Types with type parameters, that model.ts imports too
export type Handler<E = string> = (event: E) => void;
export type Pair<A, B = A> = [first: A, second: B];
export type Maybe<T> = T | undefined;
/** `next` is another page's, and TS may hold a `null` in `first` */
export interface Page<T> { items: readonly T[]; first?: T | null; next?: Page<T> }
export interface Series<T> { name: string; values: readonly T[]; peak?: T }
