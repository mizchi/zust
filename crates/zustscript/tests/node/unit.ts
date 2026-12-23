export type Unit = { name: string };
export function label(n: number, unit: Unit): string {
  return `${n} ${unit.name}`;
}
