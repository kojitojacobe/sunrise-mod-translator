# JavaS

Compilador de mods Java (NeoForge) para o [Starling](https://github.com/starling-client/starling), a versão do Minecraft em
Rust para Android: lê o `.jar` do mod, transforma o código Java em Rust e gera um mod do Starling.

**Em desenvolvimento.** A ligação com o jogo, feita para o Horizon, está sendo refeita para a API de mods do Starling.
Por enquanto ela cobre só o que um mod desenha no HUD (a tela do jogo): blocos, itens, mobs, telas próprias, teclas e
servidor ainda não.

## Origem

É um fork do [Universal Mod Translator](https://github.com/GUNNA-at/horizon-mod-translator), de GUNNA-at e dos
colaboradores do [Horizon](https://github.com/horizon-rust/horizon). O tradutor e a biblioteca que imita o Minecraft e
o NeoForge são trabalho deles; o README original está em
[docs/translator/README-original.md](docs/translator/README-original.md). O ramo `mod-translator` guarda o projeto
original inteiro. O ramo `starling` tem só o que o compilador usa.

## Partes

| Pasta | O que faz |
|---|---|
| `crates/sunrise-mod-translator` | Lê o `.jar` e traduz o código Java para Rust |
| `crates/sunrise-compat-core` | A base: objetos, memória e a interface `Host`, os pedidos feitos ao jogo |
| `crates/sunrise-mod-translator/src/starling*` | A ligação com o Starling: gera o mod e responde à `Host` |
| `crates/sunrise-compat` | Imita as funções do Java, do Minecraft e do NeoForge |
| `crates/sunrise-port-pack` | Converte receitas, texturas, tags e outros dados do mod |
| `crates/sunrise-mods`, `crates/sunrise-shader-api` | Leitura de pacotes de mods, usada pelas partes acima |

## Usar

```sh
cargo build -p sunrise-mod-translator
target/debug/sunrise-mod-translator coverage mod.jar   # quanto do mod já é atendido
target/debug/sunrise-mod-translator bundle mod.jar saida --starling mod-starling   # gera o mod do Starling
```

## Regras

- Nunca envie `.jar` de mods, nem arquivos do Minecraft. `git config core.hooksPath .githooks` confere isso a cada commit.
- Cada mod tem a licença dele: traduzir para uso próprio não dá direito de publicar o resultado.

## Licença

MIT, como o original: veja [LICENSE](LICENSE) e [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
