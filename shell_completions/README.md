# Shell completions

Completions of the options of minamo for Bash, Zsh and fish. Run the commands in this directory.

## Install

### Bash

```sh
# System-wide installation (requires root)
sudo cp bash/minamo /etc/bash_completion.d/

# User installation
mkdir -p ~/.local/share/bash-completion/completions
cp bash/minamo ~/.local/share/bash-completion/completions/
```

### Zsh

```sh
# System-wide installation (requires root)
sudo cp zsh/_minamo /usr/share/zsh/site-functions/

# User installation
mkdir -p ~/.local/share/zsh/site-functions
cp zsh/_minamo ~/.local/share/zsh/site-functions/
# Add to ~/.zshrc: fpath=(~/.local/share/zsh/site-functions $fpath)
```

### fish

```sh
# System-wide installation (requires root)
sudo cp fish/minamo.fish /usr/share/fish/completions/

# User installation
mkdir -p ~/.config/fish/completions
cp fish/minamo.fish ~/.config/fish/completions/
```

## Usage

They work in every shell that starts after the installation.

To see whether they work, type `minamo --` and press Tab.

## Changing them

The files are written by hand after the options in `src/cli.rs`. A new or changed option goes into
all three, with its English help in those of Zsh and fish. A test compares them.
