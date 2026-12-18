import { describe, it, expect } from 'vitest';

describe('math', () => {
  it('adds', () => {
    expect(1 + 1).toBe(2);
  });
  describe.each([[1]])('table %i', (n) => {
    it('works', () => {});
  });
});
