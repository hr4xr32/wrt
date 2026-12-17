INSERT INTO accounts(phone,name,role) VALUES ('70000000001','Алексей','admin'),('70000000002','Мария','moderator'),('70000000003','Денис','member'),('70000000004','Анна','member'),('70000000005','Максим','member');
INSERT INTO companies(owner,name,kind,plan,profile,valid_until,lat,lon,branches_geo) VALUES
 (3,'Атлас Моторс','dealer','business','{"about":"Автомобили с пробегом и новые модели. Осмотр по предварительной записи.","phone":"+7 000 000-00-03","address":"Москва, Ленинградский проспект, 12","hours":"Ежедневно с 9:00 до 21:00","branches":"Казань, ул. Техническая, 10","special":"Диагностика перед покупкой включена"}',now()+interval '1 year',55.79,37.55,'[{"name":"Казань","address":"Казань, ул. Техническая, 10","lat":55.76,"lon":49.14}]'::jsonb),
 (4,'Пит-стоп','shop','shop','{"about":"Комплектующие для легковых автомобилей","hours":"09:00 – 19:00","address":"Казань, ул. Пушкина, 8","phone":"+7 000 000-00-04"}',now()+interval '1 year',55.79,49.12,'[]'::jsonb);
INSERT INTO members VALUES(1,3,'owner'),(2,4,'owner');
INSERT INTO listings(uid,company,category,make,model,year,km,price,city,demo_photo,attrs,lat,lon,title,status,expires,search,updated,description,stock)
SELECT seller,firm,kind,brand,series,production,mileage,amount,place,photo,specs::jsonb,latitude,longitude,heading,'published',now()+interval '30 days',
 terms,now()-position*interval '13 minutes',details,quantity
FROM (VALUES
 (1,3,1,'cars','BMW','M5',2021,38500,9450000,'Москва',3,'{"Кузов":"Седан","Коробка":"Автомат","Двигатель":"Бензин","Объём, л":"4.4","Привод":"Полный","Мощность, л.с.":"600","Состояние":"С пробегом"}',55.79,37.55,'BMW M5 Competition','f90','Белый седан с полным приводом. Два комплекта колёс, сервисная книжка. Осмотр по записи.',1),
 (2,5,NULL,'cars','Mercedes-Benz','AMG GT',2020,27400,12900000,'Санкт-Петербург',11,'{"Кузов":"Купе","Коробка":"Робот","Двигатель":"Бензин","Объём, л":"4.0","Привод":"Задний","Мощность, л.с.":"522","Состояние":"С пробегом"}',59.94,30.31,'Mercedes-Benz AMG GT','mercedes benz','Графитовый кузов и кожаный салон. Бережная эксплуатация в тёплый сезон.',1),
 (3,3,1,'cars','Chevrolet','Camaro',2019,46100,4190000,'Казань',7,'{"Кузов":"Купе","Двигатель":"Бензин","Коробка":"Автомат","Объём, л":"2.0","Привод":"Задний","Состояние":"С пробегом"}',55.78,49.13,'Chevrolet Camaro','camaro','Спортивное купе с автоматической коробкой. Оригинальная окраска, один владелец.',1),
 (4,5,NULL,'cars','Ford','Expedition',2022,32600,8550000,'Краснодар',8,'{"Двигатель":"Бензин","Объём, л":"3.5","Кузов":"Внедорожник","Коробка":"Автомат","Привод":"Полный","Состояние":"С пробегом"}',45.03,38.97,'Ford Expedition','expedition','Семиместный салон, панорамная крыша, адаптивный круиз-контроль.',1),
 (5,3,1,'cars','Audi','R8',2018,31200,14900000,'Москва',23,'{"Кузов":"Купе","Двигатель":"Бензин","Коробка":"Робот","Объём, л":"5.2","Мощность, л.с.":"610","Привод":"Полный"}',55.75,37.6,'Audi R8 V10 plus','audi r8','Атмосферный V10 и полный привод quattro. Обслуживание у профильного дилера.',1),
 (6,5,NULL,'cars','Tesla','Roadster',2020,150,16900000,'Москва',5,'{"Двигатель":"Электро","Кузов":"Купе"}',55.8,37.63,'Tesla Roadster','roadster','Демонстрационный концепт-кар. Не является реальным предложением.',1),
 (7,3,1,'cars','Ford','Mustang',2018,56800,3390000,'Омск',10,'{"Двигатель":"Бензин","Коробка":"Автомат","Объём, л":"2.3","Кузов":"Купе"}',54.98,73.37,'Ford Mustang','mustang','Тёмный кузов, подогрев сидений, летняя и зимняя резина.',1),
 (8,5,NULL,'cars','Volkswagen','Beetle',1972,128000,1350000,'Сочи',13,'{"Двигатель":"Бензин","Коробка":"Механика","Объём, л":"1.3"}',43.6,39.72,'Volkswagen Beetle','zhuk','Исторический автомобиль после реставрации.',1),
 (9,5,NULL,'moto','Honda','CB750',1981,54200,450000,'Сочи',14,'{"Вид":"Мотоцикл","Кубатура, см³":"750"}',43.57,39.74,'Honda CB750','honda','Классический мотоцикл для города и путешествий.',1),
 (10,4,2,'parts','Bosch','P85020',NULL,NULL,4800,'Казань',NULL,'{"Раздел":"Тормоза","Артикул":"P85020","Совместимость":"Volkswagen Golf"}',55.79,49.12,'Передние тормозные колодки','volkswagen golf p85020','Комплект на одну ось. Подбор по артикулу.',14),
 (11,4,2,'tires','Continental','PremiumContact',NULL,NULL,12500,'Казань',NULL,'{"Вид":"Шины","Сезон":"Лето","Ширина":"225","Профиль":"45","Диаметр R":"17","Совместимость":"Volkswagen Golf"}',55.78,49.12,'Continental 225/45 R17','volkswagen golf','Цена за одну шину.',8),
 (12,3,1,'special','Komatsu','PC200',2017,NULL,6800000,'Пермь',NULL,'{"Вид":"Экскаватор","Моточасы":"5400","Ходовая":"Гусеничная"}',58.01,56.25,'Экскаватор Komatsu PC200','komatsu','Обслужен, ковш в комплекте.',1),
 (13,3,1,'commercial','КамАЗ','5490',2019,305000,4580000,'Казань',NULL,'{"Вид":"Тягач","Колёсная формула":"4×2"}',55.8,49.18,'КамАЗ 5490','kamaz','Седельный тягач, пройдено ТО.',1),
 (14,4,2,'services','Пит-стоп','СТО',NULL,NULL,2500,'Казань',15,'{"Услуга":"Диагностика"}',55.79,49.11,'Диагностика подвески','diagnostika','Осмотр на подъёмнике с отчётом.',1),
 (15,3,1,'water','Yamaha','VX',2022,NULL,1290000,'Сочи',NULL,'{"Тип":"Гидроцикл","Моточасы":"92"}',43.56,39.74,'Yamaha VX','yamaha','Для прогулок по воде, с чехлом.',1)
) AS seed(position,seller,firm,kind,brand,series,production,mileage,amount,place,photo,specs,latitude,longitude,heading,terms,details,quantity);
INSERT INTO fitment(listing,model_id,family)
SELECT item.id,vehicle.id,CASE item.category WHEN 'parts' THEN 'part' ELSE 'tire' END
FROM listings item CROSS JOIN models vehicle WHERE item.category IN ('parts','tires')
AND vehicle.kind='car' AND vehicle.make='Volkswagen' AND vehicle.model='Golf';

INSERT INTO categories(slug,title,parent_slug,fields,active_limit,period_limit) VALUES
 ('brakes','Тормозная система','parts','{}',5,10),
 ('brake-pads','Тормозные колодки','brakes','{"Ось":["Передняя","Задняя"]}',5,10),
 ('passenger-tires','Легковые шины','tires','{}',5,10),
 ('summer-tires','Летние шины','passenger-tires','{}',5,10);
UPDATE listings SET category='brake-pads' WHERE id=10;
UPDATE listings SET category='summer-tires' WHERE id=11;
