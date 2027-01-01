<script setup lang="ts">
// A slow green gradient drawn with WebGPU. Without WebGPU, a simpler CSS one drifts in its place.
const canvas = useTemplateRef('canvas')
const drawn = ref(false)
const paused = ref(true)
let stop = () => {}
let update = () => {}
let release = () => {}
let started = false
let gone = false

onMounted(() => {
  if (!canvas.value) return
  let seen = typeof IntersectionObserver === 'undefined'
  const visibility = () => {
    if (gone) return
    paused.value = !seen || document.hidden
    if (!paused.value && !started && navigator.gpu) {
      started = true
      void start()
    }
    else update()
  }
  const watch = seen ? undefined : new IntersectionObserver(([entry]) => {
    seen = !!entry?.isIntersecting
    visibility()
  })
  watch?.observe(canvas.value)
  document.addEventListener('visibilitychange', visibility)
  visibility()
  stop = () => {
    watch?.disconnect()
    document.removeEventListener('visibilitychange', visibility)
  }
})

async function start() {
  try {
    const [vgpu, { default: shader }] = await Promise.all([import('vgpu'), import('./aurora.wgsl')])
    if (gone || paused.value) {
      started = false
      return
    }
    const gpu = await vgpu.init({ powerPreference: 'low-power' })
    if (gone || paused.value || !canvas.value) {
      started = false
      return gpu.dispose()
    }
    release = () => gpu.dispose()

    const surface = vgpu.surface(gpu, canvas.value, { dpr: 1, alphaMode: 'premultiplied', clearColor: [0, 0, 0, 0] })
    const dark = matchMedia('(prefers-color-scheme: dark)')
    const still = matchMedia('(prefers-reduced-motion: reduce)')
    const aurora = vgpu.effect(gpu, shader, { set: { params: { time: 0, aspect: 1, dark: 0 } } })
    let time = 20
    let last = 0
    const paint = (frame: import('vgpu').Frame) => {
      const now = performance.now()
      if (!still.matches) time += Math.min(now - last, 50) / 1000
      last = now
      const [width, height] = surface.size
      aurora.set({ params: { time, aspect: width / height, dark: dark.matches ? 1 : 0 } })
      frame.pass(surface, aurora)
      drawn.value = true
    }

    // Moves only while it can be seen, and not at all for people who ask for less motion.
    let loop: { stop(): void } | undefined
    update = () => {
      if (gone) return
      if (paused.value || still.matches) {
        loop?.stop()
        loop = undefined
        if (!paused.value) vgpu.frame(gpu, paint)
      }
      else loop ??= vgpu.frameLoop(gpu, paint, { fps: 30 })
    }
    release = () => {
      loop?.stop()
      dark.removeEventListener('change', update)
      still.removeEventListener('change', update)
      gpu.dispose()
    }
    dark.addEventListener('change', update)
    still.addEventListener('change', update)
    surface.onResize(() => { if (still.matches) update() })
    update()
  }
  catch (error) {
    release()
    release = update = () => {}
    drawn.value = false
    console.warn('The moving gradient is off:', error)
  }
}
onBeforeUnmount(() => {
  gone = true
  stop()
  release()
})
</script>

<template>
  <div class="aurora" :class="{ drawn, paused }" aria-hidden="true">
    <canvas ref="canvas" />
  </div>
</template>

<style>
.aurora { position: absolute; inset: 0 0 auto; z-index: -1; height: 480px; overflow: hidden; pointer-events: none; mask-image: linear-gradient(#000 45%, transparent); }
.aurora::before, .aurora::after { content: ''; position: absolute; inset: -30% -20% 0; animation: drift 9s ease-in-out infinite alternate; }
.aurora::before {
  background:
    radial-gradient(45% 75% at 25% 20%, light-dark(#8feda366, #1a9e474d), transparent),
    radial-gradient(35% 55% at 60% 15%, light-dark(#dbfaccb3, #3fbf5520), transparent);
}
.aurora::after { background: radial-gradient(45% 80% at 78% 20%, light-dark(#6bdba366, #0a7a524d), transparent); animation-duration: 12s; animation-direction: alternate-reverse; }
.aurora.paused::before, .aurora.paused::after { animation-play-state: paused; }
@keyframes drift {
  from { transform: translate(-9%, -8%) scale(0.95); }
  to { transform: translate(9%, 8%) scale(1.15); }
}
@media (prefers-reduced-motion: reduce) { .aurora::before, .aurora::after { animation: none; } }
.aurora canvas { position: absolute; inset: 0; z-index: 1; width: 100%; height: 100%; opacity: 0; transition: opacity 400ms; }
.aurora.drawn canvas { opacity: 1; }
.aurora.drawn::before, .aurora.drawn::after { display: none; }
</style>
