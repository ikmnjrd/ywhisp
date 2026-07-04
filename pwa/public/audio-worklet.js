class YwhispPcmProcessor extends AudioWorkletProcessor {
  constructor() {
    super();
    this.active = false;
    this.sourceOffset = 0;
    this.port.onmessage = (event) => {
      if (event.data?.type === "set-active") {
        this.active = Boolean(event.data.active);
        if (this.active) {
          this.sourceOffset = 0;
        }
      }
    };
  }

  process(inputs) {
    if (!this.active) {
      return true;
    }

    const input = inputs[0]?.[0];
    if (!input || input.length === 0) {
      return true;
    }

    const ratio = sampleRate / 16000;
    const outputLength = Math.floor((input.length - this.sourceOffset) / ratio);
    if (outputLength <= 0) {
      this.sourceOffset -= input.length;
      return true;
    }

    const pcm = new Int16Array(outputLength);
    for (let index = 0; index < outputLength; index += 1) {
      const sourceIndex = Math.floor(this.sourceOffset + index * ratio);
      const sample = Math.max(-1, Math.min(1, input[sourceIndex] ?? 0));
      pcm[index] = sample < 0 ? sample * 0x8000 : sample * 0x7fff;
    }

    this.sourceOffset += outputLength * ratio;
    this.sourceOffset -= input.length;
    this.port.postMessage(pcm.buffer, [pcm.buffer]);
    return true;
  }
}

registerProcessor("ywhisp-pcm-processor", YwhispPcmProcessor);
