import { expect, test } from 'bun:test'

import { formatAge, formatMemory, shortPath } from './format'

test('ages', () => {
  const minute = 60_000
  expect(formatAge(-5)).toBe('just now')
  expect(formatAge(59 * minute)).toBe('59m')
  expect(formatAge(192 * minute)).toBe('3h 12m')
  expect(formatAge(1500 * minute)).toBe('1d 1h')
})

test('memory', () => {
  expect(formatMemory(543 * 1024 ** 2)).toBe('543 MB')
  expect(formatMemory(1536 * 1024 ** 2)).toBe('1.5 GB')
})

test('paths', () => {
  expect(shortPath('C:\\work\\apps\\shop\\')).toBe('…\\apps\\shop')
  expect(shortPath('C:\\shop')).toBe('C:\\shop')
})
