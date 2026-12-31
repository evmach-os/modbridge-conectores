# mb-cyberpunk-stereo

Faz o Cyberpunk 2077 2.51 desenhar os dois olhos no mesmo quadro, um em cada metade da imagem, usando o modo de monitor 3D
que o jogo já tem. Também entrega a profundidade de cada quadro. Desligado por padrão; versão desconhecida = nada liga.

```rust
prepare()?;                       // uma vez, quando a DLL entra, antes de o jogo criar o vídeo
let eyes = Eyes::new([(pose_e, fov_e), (pose_d, fov_d)])?;
turn_on(&eyes)?;                  // com o jogo aberto; pode levar até 2 s, fora da thread do jogo
set_eyes(&eyes);                  // se a distância entre os olhos mudar
turn_off()?;                      // volta para uma imagem só
```

Para desenhar só um olho, com uma lente que cobre os dois (o outro sai da profundidade, em `mb-vr-d3d12`):

```rust
wide::turn_on(lente)?; // troca ao vivo com `wide::set_lens`
depth::watch(copiar)?;                          // a profundidade de cada quadro; precisa de DLSS, DLAA ou Ray Reconstruction
eyes::fov_of(&view_to_clip);                    // com que lente uma imagem foi feita
wide::turn_off()?;
```

Mande ao headset a metade de cada olho (`eyes::halves`) com a lente de `eyes.rendered()`, não com a original.

Conferir, só lendo:

```powershell
cargo run -p mb-cyberpunk-stereo --example estereo -- arquivo "<jogo>\bin\x64\Cyberpunk2077.exe"
cargo run -p mb-cyberpunk-stereo --example estereo -- jogo PID 10
```

Achados e limites: `conectores/cyberpunk2077/docs/rtti-notes.md`, §9. O caminho e o contrato do monitor vêm do estudo de
[cyberpunk-vr-port](https://github.com/dariulone/cyberpunk-vr-port), (c) 2026 dariulone, MIT.
