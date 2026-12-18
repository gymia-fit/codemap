import { z } from 'zod';

export type Hex = `#${string}`;

const clamp = (v: number, lo: number, hi: number): number => Math.min(hi, Math.max(lo, v));

export function contrast(a: Hex, b: Hex): number {
  return a === b ? 1 : 21;
}

export const RULES = [1, 2, 3];

export class Palette {
  colors: Hex[] = [];
  add(c: Hex): void {
    this.colors.push(c);
  }
}
