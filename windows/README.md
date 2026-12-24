# Stats Overlay para Windows 11

Versão em Rust do Stats Overlay: a mesma pílula flutuante com **CPU**, **RAM**,
**GPU** e **VRAM**, e o painel para **parar (■)** ou **matar (☠)** processos.
É um único `.exe`, sem instalação e sem dependências.

## Uso

| Ação | Como |
|---|---|
| Mover | Arraste a pílula (a posição fica salva) |
| Abrir/fechar processos | **•••** ou dois cliques na pílula; `Esc` fecha |
| Matar (☠) | Encerra na hora, sem salvar nada |
| Parar (■) | Para o serviço, fecha a janela ou envia Ctrl+C, conforme o processo |
| Opacidade, tema, iniciar com o Windows, sair | Botão direito na pílula ou no ícone da bandeja |
| Ocultar/mostrar | Clique no ícone da bandeja |

☠ e ■ pedem dois cliques: o primeiro arma o botão por 3 s, o segundo executa.

## Diferenças em relação à versão Linux

| Linux | Windows |
|---|---|
| `SIGKILL` | `TerminateProcess` |
| `systemctl stop` | Gerenciador de Serviços do Windows |
| `SIGTERM` | Fecha as janelas (como o X) ou envia Ctrl+C ao console |
| `pkexec` | UAC, só quando o Windows nega acesso |
| `nvidia-smi` | NVML, a biblioteca que o `nvidia-smi` usa |
| sysfs (AMD) | Contadores do Windows, para AMD e Intel, sem temperatura |

- **Sem janela nem console**, um processo não tem como ser fechado com
  delicadeza. O ■ avisa isso, em vez de matar.
- **O Ctrl+C vale para o console inteiro**: outros programas rodando na mesma
  janela de terminal também o recebem.
- **`svchost.exe` com vários serviços**: o ■ não age, para não derrubar os demais.
- **Protegidos**: `csrss`, `lsass`, `dwm`, `explorer` e outros, além dos serviços
  essenciais e de tudo que o próprio Windows marca como crítico.
- **Memória na aba Processos**: conjunto de trabalho privado, como na lista do
  Gerenciador de Tarefas.

## Compilar

Instale o Rust (https://rustup.rs) e dê dois cliques em `build.bat`. O executável
sai em `..\dist\Stats-build.<NN>-windows-amd64.exe`, com o número subindo sozinho.
Testes: `cargo test`.

## Diagnóstico

`Stats-build.NN-windows-amd64.exe --diagnostico relatorio.txt` grava tudo que o
programa consegue ler na máquina. Útil se algum número parecer errado.

Configurações: `%APPDATA%\stats-overlay\config.json`.

## Código

| Arquivo | Função |
|---|---|
| `src/main.rs` | Início e linha de comando |
| `src/janela.rs` | Pílula, painel, menu e bandeja |
| `src/tela.rs` | Desenho (Direct2D) |
| `src/sistema.rs` | CPU, RAM, processos, serviços e proteção |
| `src/gpu.rs` | GPU, VRAM e processos da GPU |
| `src/acoes.rs` | Parar, matar e elevação |
| `src/config.rs` | Configurações e início automático |
