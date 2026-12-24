// Fields that may be left out, or be `undefined`: an `Option` in users.zsc
export interface User {
  id: number;
  nick?: string;
  readonly address?: Address;
  tags?: string[]
  age: number | undefined;
}
interface Address { city: string; zip?: string | null }
export type Shape = { kind: "circle"; r: number; label?: string } | { kind: "empty"; why: undefined | string };

export const byCity = (us: readonly User[], city: string): User | undefined => us.find((u) => u.address?.city === city);
export const full = (u: User): string => u.nick ?? `user ${u.id}`;
