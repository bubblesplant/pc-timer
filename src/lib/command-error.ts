export function errorMessage(error: unknown, fallback: string) {
  return typeof error === 'string' && error ? error : fallback
}
