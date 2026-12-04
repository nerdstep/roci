import { expect, test } from 'bun:test'

import {
  formatAge,
  formatClock,
  formatCores,
  formatDuration,
  formatMemory,
  formatRate,
  formatTime,
  shortPath,
} from './format'

test('ages', () => {
  const minute = 60_000
  expect(formatAge(-5)).toBe('just now')
  expect(formatAge(59 * minute)).toBe('59m')
  expect(formatAge(192 * minute)).toBe('3h 12m')
  expect(formatAge(1500 * minute)).toBe('1d 1h')
})

test('durations', () => {
  expect(formatDuration(59_000)).toBe('< 1m')
  expect(formatDuration(288 * 60_000)).toBe('4h 48m')
})

test('memory', () => {
  expect(formatMemory(543 * 1024 ** 2)).toBe('543 MB')
  expect(formatMemory(1536 * 1024 ** 2)).toBe('1.5 GB')
})

test('paths', () => {
  expect(shortPath('C:\\work\\apps\\shop\\')).toBe('…\\apps\\shop')
  expect(shortPath('C:\\shop')).toBe('C:\\shop')
})

test('clock speeds', () => {
  expect(formatClock(285)).toBe('285 MHz')
  expect(formatClock(4421)).toBe('4.42 GHz')
})

test('rates', () => {
  expect(formatRate(0)).toBe('0 KB/s')
  expect(formatRate(640)).toBe('640 KB/s')
  expect(formatRate(1010)).toBe('1.0 MB/s')
  expect(formatRate(1536 * 1024)).toBe('1.5 GB/s')
})

test('times', () => {
  expect(formatTime(0)).toBe('0:00')
  expect(formatTime(64_700)).toBe('1:05')
  expect(formatTime(3_725_000)).toBe('1:02:05')
})

test('cores', () => {
  expect(formatCores(0.97)).toBe('1 core')
  expect(formatCores(2.54)).toBe('2.5 cores')
})
