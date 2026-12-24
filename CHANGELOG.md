# Changelog

Formato baseado em [Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/).

## [1.2.0] - 2026-12-24

### Adicionado
- Versão para Windows 11, reescrita em Rust, na pasta `windows/`: um único
  `.exe`, gerado em `dist/Stats-build.<NN>-windows-amd64.exe`.
- Só no Windows: uso de GPU por processo, tema claro, ícone na bandeja, opção
  "Iniciar com o Windows" e painel que abre para cima perto da base da tela.

A versão Linux não mudou e continua em 1.1.0.

## [1.1.0] - 2026-12-19

### Adicionado
- Medição de CPU na pílula (média de todos os núcleos), com mini barra.

### Alterado
- Nova ordem da pílula: CPU · RAM · GPU · VRAM.

## [1.0.0] - 2026-12-18

### Adicionado
- Pílula flutuante, translúcida e sempre no topo, com GPU (uso e temperatura),
  VRAM e RAM, cada uma com uma mini barra animada (azul → âmbar → vermelho).
- Botão discreto **•••** que abre o painel de processos, com abas **GPU** e
  **Processos** (top 25 por memória, com CPU%).
- Ações por processo: **☠** mata (`SIGKILL`); **■** para o serviço systemd do
  processo ou envia `SIGTERM`. As duas pedem confirmação com dois cliques.
- Elevação via `pkexec` para processos de outros usuários e serviços do sistema.
- Proteção para processos essenciais da sessão (gnome-shell, Xwayland, systemd…).
- Arrastar para mover, com a posição salva; menu do botão direito com opacidade
  e opção de sair; visível em todas as áreas de trabalho.
- Suporte básico a GPU AMD via sysfs.
- `install.sh` (menu de aplicativos e início automático) e `backup.sh`.

- `build-deb.sh`: gera o pacote `dist/Stats-build.<NN>-linux-amd64.deb`, com
  comando `stats-overlay`, atalho no menu, ícone próprio e início automático.

### Alterado
- Código movido para `stats-source/`.
- `backup.sh` agora gera `backup/stats-<versão>.build.<NN>.tar.gz`, com o número
  do build sequencial dentro de cada versão (ex.: `stats-1.0.build.01.tar.gz`).
