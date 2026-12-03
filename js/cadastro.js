
const form = document.getElementById("formCadastro");
const mensagem = document.getElementById("mensagem");
const botao = document.getElementById("btnCadastro");

form.addEventListener("submit", async (event) => {

    event.preventDefault();

    const nome = document.getElementById("nome").value.trim();
    const email = document.getElementById("email").value.trim();
    const senha = document.getElementById("senha").value;

    const confirmarSenha =
        document.getElementById("confirmarSenha").value;

    mensagem.textContent = "";
    mensagem.className = "";

    if (senha !== confirmarSenha) {
        mensagem.textContent = "As senhas não coincidem.";
        mensagem.className = "erro";
        return;
    }

    if (senha.length < 8) {
        mensagem.textContent =
            "A senha precisa ter pelo menos 8 caracteres.";

        mensagem.className = "erro";
        return;
    }

    botao.disabled = true;
    botao.textContent = "Criando sua conta...";

    try {

        const resposta = await fetch(
            "http://127.0.0.1:3000/api/cadastro",
            {
                method: "POST",

                headers: {
                    "Content-Type": "application/json"
                },

                body: JSON.stringify({
                    nome,
                    email,
                    senha
                })
            }
        );

        if (!resposta.ok) {
            const erro = await resposta.text();
            throw new Error(erro || "Erro ao criar conta.");
        }

        const dados = await resposta.json();

        mensagem.textContent = dados.mensagem;
        mensagem.className = "sucesso";

        form.reset();
        setTimeout(() => {
    window.location.replace("login.html");
}, 1500);

    } catch (erro) {

        mensagem.textContent = erro.message;
        mensagem.className = "erro";

    } finally {

        botao.disabled = false;
        botao.textContent = "Criar minha conta";

    }

});
