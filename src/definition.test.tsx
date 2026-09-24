import { describe, expect, it } from 'vitest'
import { createTestRoot, hasNativeTestRenderer } from '@gpuix/react/testing'
import { Definition } from './definition'

const supported = hasNativeTestRenderer ? it : it.skip
describe('Definition', () => {
  supported('preserves block boundaries and inline emphasis', async () => {
    const root = createTestRoot()
    await root.render(
      <Definition html={'<div class="hw">hello</div><p>A <b>greeting</b>.</p><ul><li>first meaning</li><li>second meaning</li></ul>'} />,
    )

    expect(root.renderer.getPaintedText()).toContain('hello')
    expect(root.renderer.getPaintedText()).toContain('A greeting.')
    expect(root.renderer.getPaintedText()).toContain('• first meaning')
    expect(root.renderer.getPaintedText()).toContain('• second meaning')
  })
})
