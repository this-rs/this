# Vérificateurs indépendants : migration Rust

Le parent de référence est This
[e539bc37f7df3648e1d071e5a0f449d591b8fd71](https://github.com/this-rs/this/tree/e539bc37f7df3648e1d071e5a0f449d591b8fd71),
arbre 589588bd327c8fbc4c5d3f5283f7898179b63411. Les quinze anciens
vérificateurs Python ajoutés après main 6a4f646833ccac0afba40eac91b81bacbb1504b8
restent consultables octet pour octet dans ce parent immuable. Ils ne sont plus
des dépendances d'exécution de ces campagnes. Les données, protocoles signés,
manifestes et seuils historiques n'ont pas été remplacés. La mention du
générateur historique dans allocation/PROTOCOL.md est conservée volontairement.

Les nouveaux contrôles sont indépendants du résolveur : cerner l'identité des
reçus, les préfixes payés, les projections, les exclusions, les coûts, les
marges, les bornes d'intervalle et les comparaisons n'est pas une nouvelle
preuve des certificats SAT natifs ou de la physique. La sérialisation ordonnée
des structures signées est distincte de la sérialisation canonique des cartes.

Les deux archives de CI de l'ancien arbre (run 53219766303) sont le témoin
d'entrée figé, non une qualification du nouvel arbre :

- research-journal, artifact 18438258490, SHA256
  efc1112c926b962314a7ec889b74058da7e3d92cc3a0ebaea6627083c1e95c19.
- fresh-receipts, artifact 18440859483, SHA256
  bafb38ece5785fc52381f756a65ddc7c6554fae50f36591474cc010dac416ddc.

La réexécution des auditeurs Rust sur ces reçus conserve les sorties
historiques octet pour octet. Le test d'interruption utilise aussi un témoin
indépendant avec SIGKILL et marqueur durable, mais n'a pas rejoué le producteur
OBrain. La comparaison du lecteur Atelier emploie des documents historiques
et des adaptateurs simulés, pas un nouveau rejeu natif. Le test connecté
positif des campagnes de producteurs reste à qualifier. Les recombinaisons
d'échelle ne sont pas un nouvel échantillon indépendant. Il n'y a pas de
prétention de supériorité temporelle ou de qualification du nouvel arbre
avant sa propre CI.

## Références de portage

Les dix paquets de revue sont conservés séparément de l'arbre source ; leurs
sommes SHA256 et l'ancien parent permettent de vérifier leur provenance.
Les anciens fichiers sources sont archivés sans modification dans le reçu
de consolidation, et leurs empreintes sont listées ci-dessous.

02c6126f75a24be6982b2ed46c9bdb5d1a0c714f06ca864d4434ad41e0bdcf02  ./experiments/live-observations/verify_views.py
8e527e74622e2e7c699cec472d1c0b8c5bbdaff59a613e3a4771480e7a5d1772  ./experiments/meta-rhizome/allocation/boundary/finite_verify.py
3377501e0fae1673326ce6e91ff13334a36c727b3349b3842564aabf3ac4d675  ./experiments/meta-rhizome/allocation/boundary/orders.py
929b2c59282eb5841de868810ec453b4cfc37e2734ac5147cb9d3bdb6a8a94b3  ./experiments/meta-rhizome/allocation/boundary/test_verify.py
8271c76cb97b081e39036f4d9d6c3b5550088c4c767da238f9c18fd1413d3bc6  ./experiments/meta-rhizome/allocation/fresh/dual.py
8ef4d7a6933cdae5bf9350feb857ff3e3afeb9aeeff5ca94a58b5754437592a1  ./experiments/meta-rhizome/allocation/fresh/finite.py
b8552871482994104a798c9f74b060c4d7cfc51aa2005a3010b0ac386dd04edc  ./experiments/meta-rhizome/allocation/fresh/scale.py
9434c9ceafc0f48d770d6d5fe3424270ae7175c5d9da9f6b99057730d672b013  ./experiments/meta-rhizome/allocation/fresh/test_verify.py
8a91ce70508862a3517b9b3896530cf06d963dd5f417c7101e484dab03142220  ./experiments/meta-rhizome/allocation/fresh/verify.py
94ad04141968f5fe71578e39ef6e055e42c17f7f27c408643e73bc02bb7d4380  ./experiments/meta-rhizome/allocation/viability/cross_check.py
515169019dbcb9b4971f4735d8902cc7c011b4f3cfb0c488e7704eb8d5c7e1b9  ./experiments/meta-rhizome/allocation/viability/finite_verify.py
4887dadc0fa190afebeba023c49cc26a6139468a77e914d6d5188139aee6a490  ./experiments/meta-rhizome/allocation/viability/interval_bounds.py
6a8ab8d337f4761b3d7ff5e5841d9432da5a162d380d91062bec973f2df1c5dd  ./experiments/meta-rhizome/allocation/viability/producer_verify.py
79ec2e0f5f8e0bf95a87a5e7c162603141ece5f09ea1eaabe7674e0882933903  ./experiments/meta-rhizome/allocation/viability/test_verify.py
f83c98a962413c1a1560897a8cc6ab37b15e8b2be52c370b9e7f18e4be1a3d0a  ./experiments/meta-rhizome/peer/interrupt.py

## Paquets de revue (SHA256 des archives)

- first-rust-interrupt-port : 21d9b4ea694ee08d521fb1e22d06d74822d7dc7d1fc4a578ef261f3837e43105
- second-rust-views-port : c28d9da5489343ade5e66439306cddacabcf9674b7f118ee64999bc2e9ceac84
- third-rust-boundary-port : c208a185fa308071defb2b44db3a77a31f29aa05f85f935ea206b190d841f5de
- fourth-rust-viability-finite-port : 83ff86e440cb027a5708f713307f664cccebfb4f1a4b221c105b211567b0839d
- fifth-rust-interval-cross-port : 420daf953c1a8d7294e8677738a421721b3b115a387f481851d378582aa184e7
- sixth-rust-producer-port : 987d71566e18e5e48845d9c765be009b715654c2a70e22f453f23c207afe6ad3
- seventh-rust-fresh-verify-port : 83437131ed1f3a19ea7a4eda706d714fd6cdf8f1e8a798395c26d185df7931b7
- eighth-rust-fresh-finite-port : 799d763978203fc67f6d2246d2454d28462cd72f2087af06c2ab2f92c74ee1b9
- ninth-rust-fresh-dual-port : fecf09a6baed21343ef080aab918ea9ddda936da562f5da44dd87f5da16fd913

Le dixième paquet et ce nettoyage sont documentés dans le reçu
de consolidation final, qui évite une somme autoréférentielle.

Le script check_sources.py du transfert fractal existait déjà sur main. Il
reste inchangé et relève d'un travail séparé, non de ces quinze nouveaux
vérificateurs.
