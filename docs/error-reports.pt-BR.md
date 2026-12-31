# Relatórios de erro

**Eles são opcionais.** Ficam desligados até você ligar, e tudo no app funciona igual sem eles.

Eles existem porque a maioria dos problemas nunca chega ao desenvolvedor: o app falha em uma placa ou em um sistema, e ninguém fica sabendo.

## O que vai em um relatório

| O quê | Exemplo |
| --- | --- |
| O erro | `install: folder not found: <path>` |
| Se o app fechou sozinho, a linha do código dele | `src/state.rs:120` |
| A versão do app | `0.1.3` |
| O seu sistema, só o nome | `windows` ou `linux` |
| A sua placa de vídeo e o driver dela | `GeForce RTX 4070 (32.0.15.6094)` |
| A hora, e um número aleatório do relatório | |

## O que não vai

O seu nome, o nome do computador, as suas pastas, os seus jogos, os seus arquivos ou o que você faz no app.

Um erro pode citar uma pasta ou um jogo, então o app corta isso antes de o relatório sair do seu PC. É por isso que o exemplo mostra `<path>`.

Todo serviço ao qual você se conecta vê o seu endereço de internet. O app coloca um endereço em branco no relatório, e é esse que fica guardado.

## Quando um é enviado

Só quando o próprio app fecha sozinho, ou falha ao instalar, atualizar ou remover o ANR, ao se atualizar, ao abrir uma janela ou ao procurar jogos abertos. O mesmo erro vai uma vez a cada execução do app, e nunca mais de 20 no total. Erros de antes de você ligar não são enviados, nem os de um jogo que fechou sozinho.

## Para onde vai

Para o [Sentry](https://sentry.io), um serviço que reúne erros, em servidores nos Estados Unidos, por uma conexão criptografada. O desenvolvedor deste app lê os relatórios lá, para consertar o app. O Sentry apaga cada um depois de no máximo 90 dias.

## Veja o que foi enviado

O app primeiro grava cada relatório, palavra por palavra, em `error-reports.log` no seu PC, e só depois envia. Abra o arquivo pelo botão abaixo deste texto no app, ou aqui:

- **Windows:** `%LOCALAPPDATA%\ANR Companion\error-reports.log`
- **Linux:** `~/.local/share/ANR Companion/error-reports.log`

Você pode apagar o arquivo quando quiser. Se você nunca apagou e ele não está lá, nada foi enviado.

## Ligar ou desligar

Em **Preferências**, use **Enviar relatórios de erro**. Ao desligar, nada mais é enviado a partir daquele momento.

**Relatar problema**, também em Preferências, é outra coisa: abre uma página pública no GitHub, onde você mesmo escreve o relato.
