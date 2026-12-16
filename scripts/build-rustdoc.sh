#!/usr/bin/env bash
# Собирает документацию RustDoc по комментариям Rust-кода с включением
# приватных элементов, так как приложение является бинарным крейтом.
set -euo pipefail

fail() {
    printf '%s\n' "$1" >&2
    exit 1
}

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."

# WSL может не подхватить rustup из интерактивного профиля, поэтому
# добавляем стандартный путь Cargo при отсутствии команды в PATH.
if ! command -v cargo >/dev/null 2>&1 && [[ -f ~/.cargo/env ]]; then
    source ~/.cargo/env
fi
command -v cargo >/dev/null 2>&1 || fail 'Cargo не найден. Установите Rust через rustup.'

open_docs=false
if [[ $# == 0 ]]; then
    :
elif [[ $# == 1 && $1 == --open ]]; then
    open_docs=true
else
    fail 'Запустите build-rustdoc.sh без аргументов или с --open для открытия документации.'
fi

manifest_path=src-tauri/Cargo.toml
target_dir=src-tauri/target
doc_dir=docs
doc_index="$PWD/$doc_dir/altium_project_configurator/index.html"

# Cargo всегда пишет документацию в <target-dir>/doc. Собираем её в
# стандартный target, а затем публикуем в отдельную папку docs в корне.
cargo doc --locked --no-deps --document-private-items \
    --manifest-path "$manifest_path" --target-dir "$target_dir"

# Копируем в соседнюю временную папку, чтобы ошибка копирования не удалила
# предыдущую версию документации.
staging_dir=$(mktemp -d -- "$PWD/$target_dir/.rustdoc.XXXXXXXX")
trap 'rm -rf -- "$staging_dir"' EXIT
cp -R -- "$PWD/$target_dir/doc/." "$staging_dir/"
rm -rf -- "$PWD/$doc_dir"
mv -- "$staging_dir" "$PWD/$doc_dir"
trap - EXIT

if [[ $open_docs == true ]]; then
    if command -v xdg-open >/dev/null 2>&1; then
        xdg-open "$doc_index" >/dev/null 2>&1 || true
    else
        printf '%s\n' 'Не удалось найти xdg-open. Откройте документацию вручную.' >&2
    fi
fi

printf 'Документация RustDoc: %s\n' "$doc_index"
