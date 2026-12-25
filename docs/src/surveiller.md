# Surveiller

`/metrics` donne à [Prometheus](https://prometheus.io) la mémoire du serveur, les temps de réponse de l'API et des modèles, les tokens et le coût par modèle. Écrivez votre jeton dans un fichier que Prometheus peut lire :

```yaml
scrape_configs:
  - job_name: le-collegue
    authorization:
      credentials_file: /etc/prometheus/le-collegue-token
    static_configs:
      - targets: ['le-collegue:3000']
```

`le-collegue` est ici le nom du conteneur, s'il partage un réseau Docker avec Prometheus. La mémoire n'est mesurée que sous Linux. Quelques requêtes utiles :

| À surveiller | Requête |
|---|---|
| Mémoire | `process_resident_memory_bytes{job="le-collegue"}` |
| Tokens par modèle, sur un jour | `sum by (model, kind) (increase(le_collegue_llm_tokens_total[1d]))` |
| Coût par modèle, sur un jour | `sum by (model) (increase(le_collegue_llm_cost_dollars_total[1d]))` |
| Réponse des modèles, 95 % des cas | `histogram_quantile(0.95, sum by (model, le) (rate(le_collegue_llm_request_duration_seconds_bucket[1h])))` |
| Réponse de l'API, 95 % des cas | `histogram_quantile(0.95, sum by (route, le) (rate(le_collegue_http_request_duration_seconds_bucket[5m])))` |
| Agents arrêtés par une erreur | `le_collegue_stopped_agents > 0` |
