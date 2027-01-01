# Versões

**A tag é a versão, e cada jogo tem a sua:** `<id>-v<versão>`. Nenhum arquivo guarda o número.

## Lançar

Com a `main` pronta (o que não foi visto no jogo vai dito nas notas):

```powershell
git tag residentevil4remake-v1.4.0
git push origin residentevil4remake-v1.4.0
```

**Uma tag por vez:** o GitHub não avisa a CI quando mais de três tags chegam no mesmo push.

A CI ([versao.yml](../.github/workflows/versao.yml)) testa e compila **só aquele jogo** e publica:

- `modbridge-residentevil4remake-1.4.0.zip`: o manifesto, os arquivos do jogo em `mod/`, as licenças e o `PACOTE.txt`, com a soma de cada arquivo;
- `residentevil4remake-1.4.0.json`: a ficha, o mesmo que entra no catálogo;
- `SHA256SUMS.txt`: a soma dos dois.

Depois ela refaz o `catalogo.json`, no ramo `catalogo`. O ModBridge de cada pessoa o confere a cada 6 horas, ou na hora em **Ver se há versão nova**.

A CI recusa: jogo que não existe, versão repetida ou mais velha que a publicada, menor que a 1.0.0, commit fora da `main`, e ModBridge preso fora da `main` dele. **Uma versão publicada nunca
muda:** o erro se conserta com um número novo.

- **Teste:** `residentevil4remake-v1.4.0-beta.1`. Só aparece para quem usa um ModBridge de teste (`-beta`) ou compilado em casa.
- **Ensaiar sem publicar:** Actions › Versão › Run workflow, com o jogo; ou `python ferramentas/pacote.py <id> 1.4.0` neste computador.
- **Notas:** os assuntos dos commits que tocaram no jogo desde a versão anterior. Aparecem para quem joga, como texto.

## `needs.modbridge`

Um ModBridge mais velho que o pedido continua recebendo a última versão que serve a ele; sem nenhuma, a tela pede para atualizar o ModBridge. Mudou `needs`: a versão do ModBridge precisa sair
**antes ou junto**.

## Desfazer

1. Apague a release e a tag (`gh release delete <tag> --cleanup-tag`).
2. Rode Actions › Versão › Run workflow com **só o catálogo**: a versão sai da lista, com o número do catálogo maior.

Ninguém mais a recebe. Quem já a baixou continua com ela e pode voltar à anterior na tela Jogar, em **Detalhes e manutenção**. Para levar todos a uma boa, publique um número novo.

## Se o catálogo faltar

O ModBridge procura as releases pelo formato da tag e lê a ficha de cada uma, com a mesma conferência. Por isso o nome da tag e o dos arquivos não podem mudar.
