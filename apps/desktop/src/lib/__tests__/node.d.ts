declare module "node:test" {
  export function test(name: string, callback: () => void): void;
}

declare module "node:assert/strict" {
  const assert: {
    equal(actual: unknown, expected: unknown): void;
    deepEqual(actual: unknown, expected: unknown): void;
    ok(value: unknown): void;
    throws(callback: () => unknown): void;
  };
  export default assert;
}
