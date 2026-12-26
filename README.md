# JavaS

Compilador de mods Java (NeoForge) para o [Starling](https://github.com/starling-client/starling), a versão do Minecraft em
Rust para Android: lê o `.jar` do mod, transforma o código Java em Rust e gera um mod do Starling.

**Em desenvolvimento.** A ligação com o jogo, feita para o Horizon, está sendo refeita para a API de mods do Starling.
Por enquanto ela cobre só o que um mod desenha no HUD (a tela do jogo): blocos, itens, mobs, telas próprias, teclas e
servidor ainda não. O primeiro mod convertido, o AppleSkin, compila e desenha certo num jogo simulado, mas ainda não foi
testado no Starling de verdade.

**Ramo `starling-0.9.3`:** ramo separado para o Starling 0.9.3; veja
[docs/starling-0.9.3.md](docs/starling-0.9.3.md).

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
target/debug/sunrise-mod-translator package mod-starling appleskin.smod   # compacta a pasta em um .smod
```

`mod-starling` precisa ser uma pasta nova, vazia ou gerada antes por ele. O resultado é o código-fonte de um mod;
`package` compacta essa pasta em um `.smod`, com `sunrise-mod.toml` como primeiro arquivo e sem `.sunrise/`, `target/`
nem arquivos ocultos, pronto para o launcher compilar. O `.smod` existente é substituído só depois que o novo fica
completo.

## Testes

```sh
cargo test
```

Cada envio ao ramo `starling` roda todos os testes no
[GitHub Actions](https://github.com/kojitojacobe/sunrise-mod-translator/actions). Alguns comparam o código traduzido com o
Java: sem o Java 21 e as bibliotecas do NeoForge eles são pulados no seu computador, mas no GitHub sempre rodam.

## Regras

- Nunca envie `.jar` de mods, nem arquivos do Minecraft. `git config core.hooksPath .githooks` confere isso a cada commit.
- Cada mod tem a licença dele: traduzir para uso próprio não dá direito de publicar o resultado.

## Licença

MIT, como o original: veja [LICENSE](LICENSE) e [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
