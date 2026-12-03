
const form = document.getElementById("formLogin");
const mensagem = document.getElementById("mensagem");
const botao = document.getElementById("btnLogin");

form.addEventListener("submit", async (event) => {

    event.preventDefault();

    const email = document.getElementById("email").value.trim();
    const senha = document.getElementById("senha").value;

    mensagem.textContent = "";
    mensagem.className = "";

    botao.disabled = true;
    botao.textContent = "Entrando...";

    try {

        const resposta = await fetch(
            "http://127.0.0.1:3000/api/login",
            {
                method: "POST",

                headers: {
                    "Content-Type": "application/json"
                },

                body: JSON.stringify({
                    email,
                    senha
                })
            }
        );

        if (!resposta.ok) {
            throw new Error(await resposta.text());
        }

        const dados = await resposta.json();

        sessionStorage.setItem(
            "curriculoflow_token",
            dados.token
        );

        mensagem.textContent = "Login realizado com sucesso!";
        mensagem.className = "sucesso";

        setTimeout(() => {
            window.location.replace("dashboard.html");
        }, 800);

    } catch (erro) {

        mensagem.textContent = erro.message;
        mensagem.className = "erro";

    } finally {

        botao.disabled = false;
        botao.textContent = "Entrar";

    }

});
